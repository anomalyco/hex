use super::*;
use crate::app_settings::{
    HotkeyBinding, HotkeyKey, HotkeyModifiers, LabsSettings, MeetingRetention, MeetingSettings,
    MeetingSummaries, RecordingAudioBehavior,
};
use crate::dictation::vocabulary::VocabularyEntry;
use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};
use serde::Deserialize;
use serde_json::json;
use std::sync::atomic::Ordering;

#[test]
fn old_yolo_durations_leave_the_switch_and_apps_alone() {
    for seconds in [1, 2, 3, 5, 10] {
        for enabled in [false, true] {
            for apps in [vec![], vec!["Messages", "Slack"]] {
                let (settings, repaired) = decode_value(&mut json!({"labs": {
                    "yolo_mode": enabled, "yolo_mode_apps": apps, "yolo_mode_seconds": seconds
                }}));
                assert!(!repaired);
                assert_eq!(settings.labs.yolo_mode, enabled);
                assert_eq!(settings.labs.yolo_mode_apps, apps);
                assert!(
                    serde_json::to_value(&settings.labs)
                        .unwrap()
                        .get("yolo_mode_seconds")
                        .is_none()
                );
            }
        }
    }
}

struct SettingsFile {
    path: PathBuf,
}

impl SettingsFile {
    fn new(data: &[u8]) -> Self {
        let sequence = crate::app_settings::SETTINGS_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "hex-settings-recovery-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("settings.json");
        fs::write(&path, data).unwrap();
        Self { path }
    }

    fn backups(&self) -> Vec<PathBuf> {
        fs::read_dir(self.path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .contains(".unreadable-")
            })
            .collect()
    }
}

impl Drop for SettingsFile {
    fn drop(&mut self) {
        fs::remove_dir_all(self.path.parent().unwrap()).unwrap();
    }
}

#[test]
fn base_aware_updates_keep_other_writers_and_nested_unknown_fields() {
    let file = SettingsFile::new(br#"{"future":42,"meetings":{"future":{"mode":"keep"}}}"#);
    let base = AppSettings::load_from(&file.path).unwrap();
    let mut cli = base.clone();
    cli.meetings.show_recording_indicator = !base.meetings.show_recording_indicator;
    let first = base.update_at(&cli, &file.path, Policy::default()).unwrap();
    let mut window = base.clone();
    window.sound_effect_volume = 0.37;
    let second = base
        .update_at(&window, &file.path, Policy::default())
        .unwrap();
    assert_eq!(second.sound_effect_volume, 0.37);
    assert_eq!(
        second.meetings.show_recording_indicator,
        cli.meetings.show_recording_indicator
    );
    assert!(second.source.revision > first.source.revision);
    let saved: Value = serde_json::from_slice(&fs::read(&file.path).unwrap()).unwrap();
    assert_eq!(saved["future"], 42);
    assert_eq!(saved["meetings"]["future"]["mode"], "keep");
}

/// The retired Yearly stats switch is an understood migration input, not an
/// unknown setting: a load never copies it back into the file, and its choice
/// lands on Dictation stats.
#[test]
fn a_retired_yearly_stats_key_never_returns_to_the_file() {
    let file = SettingsFile::new(br#"{"labs":{"yearly_stats":true}}"#);
    AppSettings::load_from(&file.path).unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&file.path).unwrap()).unwrap();
    assert!(
        saved["labs"].get("yearly_stats").is_none(),
        "the retired key is stripped: {saved}"
    );
    assert_eq!(saved["labs"]["history_stats"], json!(true));
}

/// The retired Inline settings search switch loads into New settings window
/// and never returns to the file.
#[test]
fn a_retired_sidebar_search_key_turns_on_new_settings_window() {
    let file = SettingsFile::new(br#"{"labs":{"sidebar_search":true}}"#);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert!(settings.labs.new_settings_window);
    let saved: Value = serde_json::from_slice(&fs::read(&file.path).unwrap()).unwrap();
    assert!(
        saved["labs"].get("sidebar_search").is_none(),
        "the retired key is stripped: {saved}"
    );
    assert_eq!(saved["labs"]["new_settings_window"], json!(true));
}

/// New settings window first shipped as `settings_rows`: its saved switch
/// and choices load under the new keys and are written back only there.
#[test]
fn new_settings_window_reads_its_first_keys() {
    let file = SettingsFile::new(
        br#"{"labs":{"settings_rows":true,"settings_rows_icons":"none","settings_rows_agents_done":true}}"#,
    );
    let (settings, issue) = AppSettings::load_checked_from(&file.path).unwrap();
    assert!(issue.is_none());
    assert!(settings.labs.new_settings_window);
    assert!(settings.labs.new_settings_window_agents_done);
    assert_eq!(
        settings.labs.new_settings_window_icons,
        crate::app_settings::SettingsRowsIcons::None
    );
    let mut changed = settings.clone();
    changed.sound_effect_volume = 0.37;
    settings
        .update_at(&changed, &file.path, Policy::default())
        .unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&file.path).unwrap()).unwrap();
    for old in [
        "settings_rows",
        "settings_rows_icons",
        "settings_rows_agents_done",
    ] {
        assert!(saved["labs"].get(old).is_none(), "{old}: {saved}");
    }
    assert_eq!(saved["labs"]["new_settings_window"], json!(true));
}

#[test]
fn an_old_lab_key_beside_its_new_name_keeps_every_lab() {
    let file = SettingsFile::new(
        br#"{"labs":{"cohere_spellings":false,"vocabulary_spellings":true,"live_text":true}}"#,
    );
    let (settings, issue) = AppSettings::load_checked_from(&file.path).unwrap();
    assert!(issue.is_none());
    assert!(settings.labs.vocabulary_spellings, "the current key wins");
    assert!(
        settings.labs.live_text,
        "other labs keep their saved values"
    );
    let mut changed = settings.clone();
    changed.sound_effect_volume = 0.37;
    settings
        .update_at(&changed, &file.path, Policy::default())
        .unwrap();
    assert!(file.backups().is_empty(), "nothing was unreadable");
    let saved: Value = serde_json::from_slice(&fs::read(&file.path).unwrap()).unwrap();
    assert!(saved["labs"].get("cohere_spellings").is_none(), "{saved}");
    assert_eq!(saved["labs"]["vocabulary_spellings"], json!(true));
}

#[test]
fn an_old_lab_key_alone_is_saved_under_its_new_name() {
    let file = SettingsFile::new(br#"{"labs":{"cohere_spellings":true}}"#);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert!(settings.labs.vocabulary_spellings);
    let mut changed = settings.clone();
    changed.sound_effect_volume = 0.37;
    settings
        .update_at(&changed, &file.path, Policy::default())
        .unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&file.path).unwrap()).unwrap();
    assert!(saved["labs"].get("cohere_spellings").is_none(), "{saved}");
    assert_eq!(saved["labs"]["vocabulary_spellings"], json!(true));
}

#[test]
fn a_retired_playground_switch_loads_cleanly_without_backup() {
    for raw in [
        br#"{"labs":{"playground":true}}"#.as_slice(),
        br#"{"labs":{"playground":false}}"#.as_slice(),
        br#"{"labs":{"cleanup_tagger":true,"cleanup_tagger_v2":false,"screen_vocabulary":false,"learn_from_corrections":true}}"#.as_slice(),
        br#"{"labs":{"live_chapters":false,"meeting_import":true,"transcript_edits":false,"meeting_speaker_names":false}}"#.as_slice(),
        br#"{"labs":{"failure_notices":false,"confirm_long_cancels":true,"meeting_indicator_display":true,"calendar_bulk_select":false}}"#.as_slice(),
        br#"{"labs":{"paste_last_picker":true,"keep_cancelled_words":false}}"#.as_slice(),
        br#"{"labs":{"paste_last_picker":false}}"#.as_slice(),
        // A development build's switch that never shipped.
        br#"{"labs":{"clean_up_on_auto":true}}"#.as_slice(),
    ] {
        let file = SettingsFile::new(raw);
        let (settings, issue) = AppSettings::load_checked_from(&file.path).unwrap();
        assert!(issue.is_none(), "retired labs switches must load cleanly");
        assert!(settings.clean_up_what_i_say);
        assert!(settings.screen_vocabulary);
        assert!(settings.learn_from_corrections);
        assert!(settings.meetings.speaker_names);
        assert!(settings.meetings.live_chapters);
        assert!(
            file.backups().is_empty(),
            "must not create unreadable backup"
        );
    }
}

/// SenseVoice Small was removed from the catalog for its upstream licence. A
/// settings file that still chooses it costs only the speech model: the rest
/// loads, launch is not refused, and the file stays as its owner left it.
#[test]
fn a_removed_catalog_model_falls_back_without_blocking_launch() {
    let raw = br#"{
        "sound_effects": false,
        "meetings": {"enabled": true},
        "transcription": {"model": "sense_voice_small", "language": "zh"}
    }"#;
    let file = SettingsFile::new(raw);
    let (settings, issue) = AppSettings::load_checked_from(&file.path).unwrap();
    assert!(
        issue.is_none(),
        "a removed model is not unreadable settings"
    );
    assert_eq!(
        settings.transcription,
        TranscriptionSelection::default(),
        "the removed model falls back to the default selection"
    );
    assert!(!settings.sound_effects);
    assert!(settings.meetings.enabled);
    assert_eq!(
        fs::read(&file.path).unwrap(),
        raw,
        "a stale model never rewrites the file"
    );
    assert!(file.backups().is_empty());
}

#[test]
fn simultaneous_updates_serialize_the_read_merge_and_write() {
    let file = SettingsFile::new(b"{}");
    let base = AppSettings::load_from(&file.path).unwrap();
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for volume in [true, false] {
            let (base, path, barrier) = (&base, &file.path, &barrier);
            scope.spawn(move || {
                let mut candidate = base.clone();
                if volume {
                    candidate.sound_effect_volume = 0.37;
                } else {
                    candidate.meetings.show_recording_indicator =
                        !base.meetings.show_recording_indicator;
                }
                barrier.wait();
                base.update_at(&candidate, path, Policy::default()).unwrap();
            });
        }
    });
    let saved = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(saved.sound_effect_volume, 0.37);
    assert_ne!(
        saved.meetings.show_recording_indicator,
        base.meetings.show_recording_indicator
    );
}

#[test]
fn a_delayed_read_cannot_republish_runtime_values_from_before_a_save() {
    let _restore = RestoredRuntime;
    let file = SettingsFile::new(b"{}");
    let base = AppSettings::load_from(&file.path).unwrap();
    let mut candidate = base.clone();
    candidate.release_microphone_while_idle = true;
    base.update_at(&candidate, &file.path, Policy::default())
        .unwrap();
    base.apply_runtime();
    assert!(crate::app_settings::microphone_policy().release_while_idle);
}

/// Removing the per-app editor must not erase or enable a saved choice. An
/// unrelated edit must also keep the separate second and four extra bindings.
#[test]
fn saved_mode_choices_and_five_shortcuts_survive_an_unrelated_edit() {
    for enabled in [false, true] {
        let binding = |key| HotkeyBinding {
            modifiers: HotkeyModifiers::control_option(),
            key: Some(HotkeyKey::named(key)),
        };
        let rows: Vec<_> = [
            ("f1", "tap"),
            ("f2", "hold"),
            ("f3", "double_tap"),
            ("f4", "hold_or_double_tap"),
        ]
        .into_iter()
        .map(|(key, mode)| json!({"binding": binding(key), "mode": mode}))
        .collect();
        let speech = json!({"model":"parakeet_v3", "language":"es"});
        let file = SettingsFile::new(&serde_json::to_vec(&json!({
            "labs": {"app_model_switching": enabled, "second_dictation_shortcut":true, "more_dictation_shortcuts":true},
            "dictation_processing": {"default_mode":{"speech":speech}, "modes":[{"name":"Work", "speech":speech}]},
            "second_dictation_hotkey":binding("f5"), "extra_dictation_hotkeys":rows,
        })).unwrap());
        let before = AppSettings::load_from(&file.path).unwrap();
        let mut edit = before.clone();
        edit.sound_effects = !before.sound_effects;
        before
            .update_at(&edit, &file.path, Policy::default())
            .unwrap();
        let after = AppSettings::load_from(&file.path).unwrap();
        assert_eq!(after.labs.app_model_switching, enabled);
        for mode in [
            &after.dictation_processing.default_mode,
            &after.dictation_processing.modes[0],
        ] {
            assert_eq!(serde_json::to_value(&mode.speech).unwrap(), speech);
        }
        assert_eq!(after.second_dictation_hotkey, Some(binding("f5")));
        assert_eq!(
            serde_json::to_value(after.extra_dictation_hotkeys).unwrap(),
            json!(rows)
        );
    }
}

/// The embedded service `hex transcribe` and the TypeScript SDK start reads
/// the saved vocabulary, its boost, and the Labs switches with the decode a
/// launch uses, writing nothing back. They produce the expected bias.
#[test]
fn the_embedded_service_reads_the_saved_vocabulary() {
    let _restore = RestoredRuntime;
    let file = SettingsFile::new(br#"{"vocabulary":["Rune"],"vocabulary_boost":"strong"}"#);
    let settings = AppSettings::apply_for_embedded_service_at(&file.path).expect("read settings");
    assert_eq!(
        settings.vocabulary,
        [VocabularyEntry {
            term: "Rune".into(),
            sounds_like: Vec::new(),
        }]
    );
    let bias =
        crate::dictation::vocabulary::bias_for(&settings.vocabulary, settings.vocabulary_boost)
            .expect("bias the saved terms");
    assert_eq!(bias.0, ["Rune"]);
    assert_eq!(bias.1.boost, Some(4.0));
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[test]
fn a_revert_before_the_host_reloads_still_publishes_a_new_revision() {
    let _restore = RestoredRuntime;
    let file = SettingsFile::new(b"{}");
    let host = AppSettings::load_from(&file.path).unwrap();
    let mut candidate = host.clone();
    candidate.release_microphone_while_idle = true;
    let window = host
        .update_at(&candidate, &file.path, Policy::default())
        .unwrap();
    // An external editor reverts before the host has seen the window's save.
    fs::write(&file.path, serde_json::to_vec(&host).unwrap()).unwrap();
    let reverted = host.refreshed().unwrap().expect("notify the window");
    assert_eq!(reverted, host);
    assert!(reverted.source.revision > window.source.revision);
    assert!(!crate::app_settings::microphone_policy().release_while_idle);
    assert!(
        reverted.refreshed().unwrap().is_none(),
        "unchanged polls stay quiet"
    );
}

#[test]
fn a_fresh_reader_cannot_authorize_a_failed_base() {
    let file = SettingsFile::new(b"[]");
    let failed = AppSettings::load_from(&file.path).unwrap();
    fs::write(&file.path, br#"{"sound_effect_volume":0.37}"#).unwrap();
    let healthy = AppSettings::load_from(&file.path).unwrap();
    let original = fs::read(&file.path).unwrap();
    let mut candidate = failed.clone();
    candidate.sound_effects = false;
    assert!(
        failed
            .update_at(&candidate, &file.path, Policy::default())
            .is_err()
    );
    assert_eq!(fs::read(&file.path).unwrap(), original);
    let mut candidate = healthy.clone();
    candidate.sound_effects = false;
    let saved = healthy
        .update_at(&candidate, &file.path, Policy::default())
        .unwrap();
    assert_eq!(saved.sound_effect_volume, 0.37);
    assert!(!saved.sound_effects);
}

#[test]
fn update_preserves_locked_values_and_backups_invalid_fields() {
    let original =
        br#"{"sound_effect_volume":"bad","meetings":{"enabled":true,"retention":"invalid"}}"#;
    let file = SettingsFile::new(original);
    let policy = Policy::default().with(crate::policy::Lock::Meetings);
    let base = AppSettings::read_managed_from(&file.path, policy)
        .unwrap()
        .0;
    assert!(!base.meetings.enabled);
    let mut candidate = base.clone();
    candidate.sound_effect_volume = 0.37;
    let saved = base.update_at(&candidate, &file.path, policy).unwrap();
    assert!(!saved.meetings.enabled);
    let raw: Value = serde_json::from_slice(&fs::read(&file.path).unwrap()).unwrap();
    assert_eq!(raw["meetings"]["enabled"], true);
    assert!(raw["meetings"].get("retention").is_none());
    assert_eq!(fs::read(&file.backups()[0]).unwrap(), original);
}

#[test]
fn failed_transaction_leaves_the_base_and_file_unchanged() {
    let file = SettingsFile::new(b"{}");
    let base = AppSettings::load_from(&file.path).unwrap();
    let damaged = br#"{"sound_effects":"bad"}"#;
    fs::write(&file.path, damaged).unwrap();
    fs::create_dir(backup_path(&file.path, damaged)).unwrap();
    let mut candidate = base.clone();
    candidate.sound_effect_volume = 0.37;
    assert!(
        base.update_at(&candidate, &file.path, Policy::default())
            .is_err()
    );
    assert_eq!(fs::read(&file.path).unwrap(), damaged);
    assert_ne!(base.sound_effect_volume, candidate.sound_effect_volume);
}

/// The note `load_for_launch` builds for `path`, without using the real
/// settings folder.
fn launch_note(path: &Path) -> Option<String> {
    match AppSettings::load_checked_from(path).unwrap().1 {
        Some(LoadIssue::Unparseable(reason)) => Some(reason.launch_note()),
        Some(LoadIssue::Unreadable) | None => None,
    }
}

/// `load_for_launch` publishes process-global runtime state; restore the defaults afterwards.
struct RestoredRuntime;

impl Drop for RestoredRuntime {
    fn drop(&mut self) {
        AppSettings::default().apply_runtime();
    }
}

#[test]
fn unreadable_load_cannot_overwrite_a_file_that_becomes_readable() {
    let file = SettingsFile::new(b"{}");
    fs::remove_file(&file.path).unwrap();
    fs::create_dir(&file.path).unwrap();
    let (settings, issue) = AppSettings::load_checked_from(&file.path).unwrap();
    assert!(matches!(issue, Some(LoadIssue::Unreadable)));

    fs::remove_dir(&file.path).unwrap();
    let original = br#"{"sound_effect_volume":0.37}"#;
    fs::write(&file.path, original).unwrap();
    assert!(settings.write_to(&file.path).is_err());
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert!(file.backups().is_empty());
}

#[test]
fn unreadable_launch_shows_a_note() {
    let _restore = RestoredRuntime;
    let file = SettingsFile::new(b"{}");
    fs::remove_file(&file.path).unwrap();
    fs::create_dir(&file.path).unwrap();
    let launch = AppSettings::load_for_launch_at(Ok(file.path.clone()));
    assert!(matches!(launch.note, Some(LaunchNote::Failed(_))));
}

#[test]
fn unset_retention_saves_a_shape_older_hex_can_read() {
    // The meeting field in 46c3c762 was non-optional, defaulting to Forever.
    #[derive(Deserialize)]
    struct OldMeetings {
        #[serde(default = "forever")]
        retention: MeetingRetention,
    }
    fn forever() -> MeetingRetention {
        MeetingRetention::Forever
    }
    assert!(serde_json::from_str::<OldMeetings>(r#"{"retention":null}"#).is_err());
    let settings: MeetingSettings = serde_json::from_str(r#"{"retention":null}"#).unwrap();
    assert_eq!(settings.retention, None);
    let written = serde_json::to_value(settings).unwrap();
    assert!(written.get("retention").is_none());
    let older: OldMeetings = serde_json::from_value(written.clone()).unwrap();
    assert_eq!(older.retention, MeetingRetention::Forever);
    let current: MeetingSettings = serde_json::from_value(written).unwrap();
    assert_eq!(current.retention, None);
    for retention in MeetingRetention::ALL {
        let written = serde_json::to_value(MeetingSettings {
            retention: Some(retention),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            serde_json::from_value::<OldMeetings>(written)
                .unwrap()
                .retention,
            retention
        );
    }
}

#[test]
fn saved_keys_are_sorted_at_every_level() {
    let file = SettingsFile::new(b"{}");
    let settings = AppSettings {
        sound_effect_volume: 0.37,
        vocabulary: vec![VocabularyEntry {
            term: "Cappuccino".into(),
            sounds_like: vec!["capuchin".into()],
        }],
        ..AppSettings::default()
    };
    settings.write_to(&file.path).unwrap();
    let raw = fs::read_to_string(&file.path).unwrap();
    let keys = assert_sorted_keys(&raw);
    assert!(keys > 40, "only {keys} keys checked");
    // f32 settings keep their short form instead of widening through `Value`.
    for (key, value) in [
        ("sound_effect_volume", "0.37"),
        ("recording_duck_volume", "0.2"),
        ("hex_microphone_strength", "1.0"),
    ] {
        let line = format!("\"{key}\": {value}");
        assert!(
            raw.lines()
                .any(|written| written.trim().trim_end_matches(',') == line),
            "settings.json has no `{line}`"
        );
    }
    let saved: Value = serde_json::from_str(&raw).unwrap();
    // These sections have several keys each, and the vocabulary entry is an
    // object inside an array, so nested objects are covered.
    assert!(saved["meetings"].as_object().unwrap().len() > 1);
    assert!(saved["transcription"].as_object().unwrap().len() > 1);
    assert_eq!(saved["vocabulary"][0]["sounds_like"], json!(["capuchin"]));
    assert_eq!(AppSettings::load_from(&file.path).unwrap(), settings);
}

/// Asserts that every object in the pretty-printed JSON `raw` has ascending
/// keys, including the objects inside arrays, and returns the number of keys it
/// checked. `Value` sorts keys as it parses, so this reads the file's own text:
/// serde_json gives every key its own line, indented two spaces per level.
fn assert_sorted_keys(raw: &str) -> usize {
    /// The key of a line that starts a member (`"key": ...`).
    fn key_at(line: &str) -> Option<&str> {
        let rest = line.strip_prefix('"')?;
        let key = &rest[..rest.find('"')?];
        rest[key.len() + 1..].starts_with(':').then_some(key)
    }
    // Each open object by the indentation of its keys, with the last key seen.
    let mut open: Vec<(usize, &str)> = Vec::new();
    let mut checked = 0;
    for line in raw.lines() {
        let indent = line.len() - line.trim_start().len();
        open.retain(|(key_indent, _)| *key_indent <= indent);
        let Some(key) = key_at(line.trim_start()) else {
            continue;
        };
        checked += 1;
        match open.last_mut() {
            Some((key_indent, previous)) if *key_indent == indent => {
                assert!(
                    *previous < key,
                    "settings.json writes \"{key}\" after \"{previous}\" at nesting level {}",
                    indent / 2
                );
                *previous = key;
            }
            _ => open.push((indent, key)),
        }
    }
    checked
}

#[test]
fn invalid_enum_resets_only_that_field_and_leaves_disk_alone() {
    let original = br#"{"recording_audio_behavior":"future-mode","sound_effect_volume":0.37,"meetings":{"enabled":true}}"#;
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(
        settings.recording_audio_behavior,
        RecordingAudioBehavior::default()
    );
    assert_eq!(settings.sound_effect_volume, 0.37);
    assert!(settings.meetings.enabled);
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert!(file.backups().is_empty());
}

#[test]
fn an_invalid_appearance_theme_resets_only_that_field() {
    let original = br#"{"labs":{"appearance":true,"appearance_theme":"sepia","live_text":true}}"#;
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert!(settings.labs.appearance);
    assert_eq!(
        settings.labs.appearance_theme,
        crate::app_settings::AppearanceTheme::default()
    );
    assert!(settings.labs.live_text);
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert!(file.backups().is_empty());
}

#[test]
fn an_invalid_dictation_style_choice_resets_only_that_field() {
    let original =
        br#"{"labs":{"dictation_style":true,"dictation_style_choice":"song","live_text":true}}"#;
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert!(settings.labs.dictation_style);
    assert_eq!(
        settings.labs.dictation_style_choice,
        crate::app_settings::DictationStyle::Polished
    );
    assert!(settings.labs.live_text);
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert!(file.backups().is_empty());
}

/// Labs › Choose meeting audio's saved source is hand-editable, so a broken
/// or unknown value keeps every other setting and loads as all computer
/// audio instead of refusing the file.
#[test]
fn an_invalid_meeting_audio_source_choice_loads_all_computer_audio() {
    let original = br#"{"labs":{"meeting_audio_source":true,"meeting_audio_source_choice":{"app":{"id":7}},"live_text":true}}"#;
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert!(settings.labs.meeting_audio_source);
    assert_eq!(
        settings.labs.meeting_audio_source_choice,
        crate::meeting::audio_source::SourceChoice::All
    );
    assert!(settings.labs.live_text);
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert!(file.backups().is_empty());
}

/// A saved choice survives a save and load, so the app or output a person
/// picked is still chosen after a restart.
#[test]
fn a_meeting_audio_source_choice_round_trips_through_settings() {
    let file = SettingsFile::new(b"{}");
    let mut settings = AppSettings::load_from(&file.path).unwrap();
    settings.labs.meeting_audio_source = true;
    settings.labs.meeting_audio_source_choice =
        crate::meeting::audio_source::SourceChoice::Output {
            id: "alsa_output.pci-0000_00_1f.3.analog-stereo".into(),
            name: "Built-in Audio".into(),
        };
    settings.write_to(&file.path).unwrap();
    let reloaded = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(
        reloaded.labs.meeting_audio_source_choice,
        settings.labs.meeting_audio_source_choice
    );
    assert!(reloaded.labs.meeting_audio_source);
}

#[test]
fn a_microphone_linger_window_outside_the_choices_loads_the_default() {
    let original = br#"{"labs":{"keep_microphone_open":true,"keep_microphone_open_seconds":45,"live_text":true}}"#;
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert!(
        settings.labs.keep_microphone_open,
        "the switch stays as saved"
    );
    assert_eq!(
        settings.labs.keep_microphone_open_seconds,
        crate::app_settings::LabsSettings::DEFAULT_KEEP_MICROPHONE_OPEN_SECONDS
    );
    assert_eq!(
        settings.labs.keep_microphone_open_for(),
        Some(std::time::Duration::from_secs(60))
    );
    assert!(settings.labs.live_text);
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert!(file.backups().is_empty());
}

#[test]
fn a_microphone_linger_window_from_the_choices_keeps_its_seconds() {
    let original = br#"{"labs":{"keep_microphone_open":true,"keep_microphone_open_seconds":180}}"#;
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(
        settings.labs.keep_microphone_open_for(),
        Some(std::time::Duration::from_secs(180))
    );
}

#[test]
fn an_invalid_voice_prompt_phrase_loads_the_default_and_keeps_its_switch() {
    let original =
        br#"{"labs":{"voice_prompt":true,"voice_prompt_phrase":"nope","live_text":true}}"#;
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert!(
        settings.labs.voice_prompt,
        "the switch stays as saved; only the phrase falls back"
    );
    assert_eq!(
        settings.labs.voice_prompt_phrase,
        crate::dictation::voice_prompt::DEFAULT_PHRASE
    );
    assert!(settings.labs.live_text);
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert!(file.backups().is_empty());
}

#[test]
fn an_invalid_stop_phrase_loads_the_default_and_keeps_its_switch() {
    let original = br#"{"labs":{"stop_phrase":true,"stop_phrase_text":"nope","live_text":true}}"#;
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert!(
        settings.labs.stop_phrase,
        "the switch stays as saved; only the phrase falls back"
    );
    assert_eq!(
        settings.labs.stop_phrase_text,
        crate::dictation::stop_phrase::DEFAULT_PHRASE
    );
    assert!(settings.labs.live_text);
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert!(file.backups().is_empty());
}

#[test]
fn an_invalid_clipboard_phrase_loads_the_default_and_keeps_its_switch() {
    let original =
        br#"{"labs":{"clipboard_phrase":true,"clipboard_phrase_text":"clip","live_text":true}}"#;
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert!(
        settings.labs.clipboard_phrase,
        "the switch stays as saved; only the phrase falls back"
    );
    assert_eq!(
        settings.labs.clipboard_phrase_text,
        crate::dictation::clipboard_phrase::DEFAULT_PHRASE
    );
    assert!(settings.labs.live_text);
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert!(file.backups().is_empty());
}

#[test]
fn an_invalid_signature_loads_the_default_and_keeps_its_switch() {
    let original = br#"{"labs":{"signature":true,"signature_text":"two\nlines","live_text":true}}"#;
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert!(
        settings.labs.signature,
        "the switch stays as saved; only the text falls back"
    );
    assert_eq!(
        settings.labs.signature_text,
        crate::dictation::signature::DEFAULT_TEXT
    );
    assert!(settings.labs.live_text);
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert!(file.backups().is_empty());
}

#[test]
fn an_empty_signature_stays_empty_and_appends_nothing() {
    let original = br#"{"labs":{"signature":true,"signature_text":"","live_text":true}}"#;
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert!(settings.labs.signature);
    assert!(settings.labs.signature_text.is_empty());
    assert_eq!(
        crate::dictation::signature::append("we ship friday", &settings.labs.signature_text, true),
        None
    );
}

#[test]
fn a_settings_file_without_the_same_line_option_keeps_the_signature_on_its_own_line() {
    let (settings, repaired) =
        decode_value(&mut json!({"labs": {"signature": true, "signature_text": "x"}}));
    assert!(!repaired);
    assert!(settings.labs.signature);
    assert!(!settings.labs.signature_same_line);
    assert_eq!(
        crate::dictation::signature::append_with(
            "see you soon",
            &settings.labs.signature_text,
            true,
            settings.labs.signature_same_line,
        ),
        Some("see you soon\nx".to_owned())
    );
}

#[test]
fn a_saved_same_line_option_loads() {
    let (settings, repaired) = decode_value(
        &mut json!({"labs": {"signature": true, "signature_text": "x", "signature_same_line": true}}),
    );
    assert!(!repaired);
    assert!(settings.labs.signature_same_line);
    assert_eq!(
        crate::dictation::signature::append_with(
            "see you soon",
            &settings.labs.signature_text,
            true,
            settings.labs.signature_same_line,
        ),
        Some("see you soon x".to_owned())
    );
}

#[test]
fn unbound_optional_shortcuts_stay_unbound_after_saving() {
    let settings = AppSettings {
        paste_last_hotkey: None,
        raw_dictation_hotkey: None,
        typed_text_hotkey: None,
        second_dictation_hotkey: None,
        terminal_paste_hotkey: None,
        ..Default::default()
    };
    let value = serde_json::to_value(&settings).unwrap();
    // Unlike retention, omitting Paste Last would restore a bound default.
    assert_eq!(value.get("paste_last_hotkey"), Some(&Value::Null));
    let loaded: AppSettings = serde_json::from_value(value).unwrap();
    assert!(loaded.paste_last_hotkey.is_none());
    assert!(loaded.raw_dictation_hotkey.is_none());
    assert!(loaded.typed_text_hotkey.is_none());
    assert!(loaded.second_dictation_hotkey.is_none());
    assert!(loaded.terminal_paste_hotkey.is_none());
}

/// A saved shortcut on the dictation chord is cleared when settings load.
/// The clear is a repair, so the file keeps its bytes until the next save.
#[test]
fn a_saved_shortcut_on_the_dictation_chord_is_cleared_on_load() {
    let shared = HotkeyBinding::default();
    let original = serde_json::to_vec(&AppSettings {
        raw_dictation_hotkey: Some(shared.clone()),
        ..AppSettings::default()
    })
    .unwrap();
    let file = SettingsFile::new(&original);
    let loaded = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(loaded.dictation_hotkey, shared);
    assert_eq!(loaded.raw_dictation_hotkey, None);
    assert_eq!(fs::read(&file.path).unwrap(), original);
}

/// A repair that puts the dictation shortcut back on its default can make it
/// share the chord a saved optional shortcut already had; that shortcut is
/// cleared after the repair, not left to match beside dictation.
#[test]
fn a_repair_that_moves_dictation_onto_a_saved_shortcut_clears_it() {
    let left_click = HotkeyBinding {
        modifiers: HotkeyModifiers::default(),
        key: Some(HotkeyKey::mouse(0).unwrap()),
    };
    let raw = HotkeyBinding::default();
    let file = SettingsFile::new(
        &serde_json::to_vec(&AppSettings {
            dictation_hotkey: left_click,
            raw_dictation_hotkey: Some(raw.clone()),
            ..AppSettings::default()
        })
        .unwrap(),
    );
    let loaded = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(loaded.dictation_hotkey, raw);
    assert_eq!(loaded.raw_dictation_hotkey, None);
}

/// Paste last dictation has no runtime filter either, so a saved one on the
/// dictation chord is cleared too.
#[test]
fn a_saved_paste_last_shortcut_on_the_dictation_chord_is_cleared_on_load() {
    let shared = HotkeyBinding::default();
    let file = SettingsFile::new(
        &serde_json::to_vec(&AppSettings {
            paste_last_hotkey: Some(shared.clone()),
            ..AppSettings::default()
        })
        .unwrap(),
    );
    let loaded = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(loaded.dictation_hotkey, shared);
    assert_eq!(loaded.paste_last_hotkey, None);
}

/// The Lab shortcuts are filtered at runtime (`active_*` skip a binding on the
/// dictation chord), so their saved value stays through a load and a save.
#[test]
fn a_second_dictation_shortcut_on_the_dictation_chord_stays_saved() {
    let shared = HotkeyBinding::default();
    let file = SettingsFile::new(
        &serde_json::to_vec(&AppSettings {
            second_dictation_hotkey: Some(shared.clone()),
            labs: LabsSettings {
                second_dictation_shortcut: true,
                ..Default::default()
            },
            ..AppSettings::default()
        })
        .unwrap(),
    );
    let base = AppSettings::load_from(&file.path).unwrap();
    assert!(base.labs.second_dictation_shortcut);
    assert_eq!(base.second_dictation_hotkey, Some(shared.clone()));
    assert_eq!(base.active_second_dictation_hotkey(), None);

    let mut candidate = base.clone();
    candidate.sound_effects = !base.sound_effects;
    let saved = base
        .update_at(&candidate, &file.path, Policy::default())
        .unwrap();
    assert_eq!(saved.second_dictation_hotkey, Some(shared.clone()));
    let reloaded = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(reloaded.second_dictation_hotkey, Some(shared));
}

/// The base-aware merge can move the dictation shortcut onto a shortcut the
/// file already saved, so the merged settings are held to the same rule
/// before they are written.
#[test]
fn a_save_that_moves_the_dictation_shortcut_clears_a_saved_shortcut_sharing_it() {
    let shared = HotkeyBinding {
        modifiers: HotkeyModifiers {
            function: true,
            ..HotkeyModifiers::default()
        },
        key: None,
    };
    let file = SettingsFile::new(
        &serde_json::to_vec(&AppSettings {
            raw_dictation_hotkey: Some(shared.clone()),
            ..AppSettings::default()
        })
        .unwrap(),
    );
    let base = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(base.raw_dictation_hotkey, Some(shared.clone()));
    let mut candidate = base.clone();
    candidate.dictation_hotkey = shared;
    let saved = base
        .update_at(&candidate, &file.path, Policy::default())
        .unwrap();
    assert_eq!(saved.raw_dictation_hotkey, None);
    let written: Value = serde_json::from_slice(&fs::read(&file.path).unwrap()).unwrap();
    assert_eq!(written["raw_dictation_hotkey"], Value::Null);
}

#[test]
fn invalid_transcription_language_keeps_unrelated_settings() {
    let file = SettingsFile::new(
        &serde_json::to_vec(&json!({
            "transcription": {"model": "parakeet_unified_en", "language": "not-a-language"},
            "sound_effect_volume": 0.37
        }))
        .unwrap(),
    );
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(settings.transcription, AppSettings::default().transcription);
    assert_eq!(settings.sound_effect_volume, 0.37);
    settings.write_to(&file.path).unwrap();
    assert_eq!(file.backups().len(), 1);
}

#[test]
fn wrong_nested_type_and_multiple_bad_fields_keep_siblings() {
    let file = SettingsFile::new(br#"{
        "meetings":{"enabled":true,"calendar":{"connected":true,"lead_minutes":"soon","remind":false}},
        "sound_effects":[], "recording_audio_behavior":"unknown", "microphone":"USB mic"
    }"#);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert!(settings.meetings.enabled);
    assert!(settings.meetings.calendar.connected);
    assert!(!settings.meetings.calendar.remind);
    assert_eq!(settings.meetings.calendar.lead_minutes, 1);
    assert!(settings.sound_effects);
    assert_eq!(settings.microphone.as_deref(), Some("USB mic"));
}

#[test]
fn bad_list_entries_do_not_discard_good_entries() {
    let (settings, repaired) = decode(
        br#"{"meetings":{"providers":[
        {"key":"good","label":"Good","policy":"always_record"},
        {"key":42,"label":"Bad"},
        {"key":"kept","label":"Kept","policy":"unknown"}
    ]}}"#,
    );
    assert!(repaired);
    assert_eq!(settings.meetings.providers.len(), 2);
    assert_eq!(settings.meetings.providers[0].key, "good");
    assert_eq!(settings.meetings.providers[1].key, "kept");
}

#[test]
fn obsolete_history_selection_lab_loads_without_repair() {
    for old in [false, true] {
        let json = format!(r#"{{"labs":{{"history_multi_select":{old},"keep_recordings":true}}}}"#);
        let (settings, repaired) = decode(json.as_bytes());
        assert!(!repaired);
        assert!(settings.labs.keep_recordings);
    }
}

#[test]
fn unknown_keys_are_ignored_without_repair() {
    let (settings, repaired) =
        decode(br#"{"future":{"flag":true},"meetings":{"future":42,"enabled":true}}"#);
    assert!(!repaired);
    assert!(settings.meetings.enabled);
}

#[test]
fn first_save_preserves_exact_original_once_even_after_reload() {
    let original =
        br#"{ "sound_theme":"future", "future_key": [1,2,3], "sound_effect_volume":0.37 }"#;
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    settings.write_to(&file.path).unwrap();
    let backups = file.backups();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(&backups[0]).unwrap(), original);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&backups[0]).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let loaded = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(loaded.sound_effect_volume, 0.37);
    loaded.write_to(&file.path).unwrap();
    assert_eq!(file.backups(), backups);
}

#[test]
fn malformed_json_uses_defaults_and_refuses_to_be_replaced() {
    let original = b"{\n    \"sound_effects\": true,\n    \"not json\":\n}";
    let file = SettingsFile::new(original);
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(settings, AppSettings::default());
    let mut modified = settings;
    modified.sound_effect_volume = 0.5;
    let error = modified.write_to(&file.path).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("isn't valid JSON"), "{message}");
    assert!(message.contains("line 4 column 1"), "{message}");
    assert!(
        message.contains("Fix or remove it, then restart Hex"),
        "{message}"
    );
    assert!(message.contains("Nothing was saved"), "{message}");
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert!(file.backups().is_empty());

    // The process still remembers the broken load: a fixed file is not
    // replaced by the defaults that load used.
    fs::write(&file.path, b"{}").unwrap();
    let error = modified.write_to(&file.path).unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("couldn't be read when Hex loaded it"),
        "{message}"
    );
    assert!(
        message.contains("Restart Hex to load the fixed file"),
        "{message}"
    );
    assert_eq!(fs::read(&file.path).unwrap(), b"{}");
    assert!(file.backups().is_empty());

    // Reading the fixed file does not clear the refusal; the save stays
    // refused until a restart or the Linux poll adopts the file.
    AppSettings::read_from(&file.path).unwrap();
    assert!(modified.write_to(&file.path).is_err());
    assert_eq!(fs::read(&file.path).unwrap(), b"{}");
    AppSettings::load_from(&file.path)
        .unwrap()
        .write_to(&file.path)
        .unwrap();
    assert!(modified.write_to(&file.path).is_err());
    assert!(file.backups().is_empty());
}

#[test]
fn stale_defaults_cannot_replace_a_file_fixed_while_the_process_runs() {
    let broken = b"{\n    \"sound_effects\": true,\n    \"not json\":\n}";
    let file = SettingsFile::new(broken);
    let stale = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(stale, AppSettings::default());

    let fixed = br#"{"sound_effect_volume":0.37}"#;
    fs::write(&file.path, fixed).unwrap();
    let error = stale.write_to(&file.path).unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("couldn't be read when Hex loaded it"),
        "{message}"
    );
    assert!(
        message.contains("Restart Hex to load the fixed file"),
        "{message}"
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixed);
    assert!(file.backups().is_empty());

    // Reading the fixed file does not clear the refusal: the running app's
    // in-memory settings are still the stale defaults that load used.
    let loaded = AppSettings::read_from(&file.path).unwrap().0;
    assert_eq!(loaded.sound_effect_volume, 0.37);
    let (read, _) = AppSettings::read_from(&file.path).unwrap();
    assert_eq!(read.sound_effect_volume, 0.37);
    let error = stale.write_to(&file.path).unwrap_err();
    assert!(format!("{error:#}").contains("couldn't be read when Hex loaded it"));
    assert_eq!(fs::read(&file.path).unwrap(), fixed);
    assert!(file.backups().is_empty());

    // A successful snapshot can save; it never authorizes the stale one.
    loaded.write_to(&file.path).unwrap();
    assert!(stale.write_to(&file.path).is_err());
    let saved: Value = serde_json::from_slice(&fs::read(&file.path).unwrap()).unwrap();
    assert_eq!(saved["sound_effect_volume"], json!(0.37));
    assert!(file.backups().is_empty());
}

#[test]
fn non_object_json_uses_defaults_and_refuses_to_be_replaced() {
    for original in [&b"null"[..], &b"[]"[..], &b"42"[..]] {
        let file = SettingsFile::new(original);
        let settings = AppSettings::load_from(&file.path).unwrap();
        assert_eq!(settings, AppSettings::default());
        let error = AppSettings::default().write_to(&file.path).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("must be a JSON object"), "{message}");
        assert!(
            message.contains("Fix or remove it, then restart Hex"),
            "{message}"
        );
        assert_eq!(fs::read(&file.path).unwrap(), original);
        assert!(file.backups().is_empty());
    }
}

#[test]
fn a_broken_settings_file_is_named_at_launch_with_its_parse_error() {
    let file = SettingsFile::new(b"{\n    \"sound_effects\": true,\n    \"not json\":\n}");
    let note = launch_note(&file.path).unwrap();
    assert!(note.contains("started with defaults"), "{note}");
    assert!(note.contains("Your file wasn't changed"), "{note}");
    assert!(note.contains("then restart Hex"), "{note}");
    assert!(note.contains("line 4 column 1"), "{note}");

    let file = SettingsFile::new(b"[]");
    assert!(
        launch_note(&file.path)
            .unwrap()
            .contains("must be a JSON object")
    );

    let file = SettingsFile::new(b"{}");
    assert!(launch_note(&file.path).is_none());
}

#[test]
fn launch_publishes_the_saved_selection_before_the_worker_starts() {
    let _restore = RestoredRuntime;
    let file = SettingsFile::new(b"{}");
    let saved = TranscriptionSelection {
        model: TranscriptionModelId::WhisperLargeV3Turbo,
        language: "fr".into(),
    };
    AppSettings {
        transcription: saved.clone(),
        ..AppSettings::default()
    }
    .write_to(&file.path)
    .unwrap();

    AppSettings::load_for_launch_at(Ok(file.path.clone()));
    assert_eq!(crate::app_settings::transcription_selection().1, saved);

    // The defaults fallback publishes too, so a launch that can't read settings starts from defaults.
    AppSettings::load_for_launch_at(Err(eyre!("settings path unavailable")));
    assert_eq!(
        crate::app_settings::transcription_selection().1,
        TranscriptionSelection::default()
    );
}

#[test]
fn backup_failure_blocks_save_and_preserves_original() {
    let original = br#"{"sound_effects":"bad"}"#;
    let file = SettingsFile::new(original);
    fs::create_dir(backup_path(&file.path, original)).unwrap();
    assert!(AppSettings::default().write_to(&file.path).is_err());
    assert_eq!(fs::read(&file.path).unwrap(), original);
}

#[test]
fn interrupted_save_reuses_the_complete_backup_but_refuses_a_partial_one() {
    let original = br#"{"sound_effects":"bad"}"#;
    let file = SettingsFile::new(original);
    backup(&file.path, original).unwrap();
    AppSettings::default().write_to(&file.path).unwrap();
    assert_eq!(file.backups().len(), 1);
    fs::write(&file.path, original).unwrap();
    fs::write(&file.backups()[0], b"partial").unwrap();
    assert!(AppSettings::default().write_to(&file.path).is_err());
    assert_eq!(fs::read(&file.path).unwrap(), original);
}

#[test]
fn save_checks_current_disk_bytes_not_only_what_was_loaded() {
    let file = SettingsFile::new(b"{}");
    let settings = AppSettings::load_from(&file.path).unwrap();
    let damaged = br#"{"sound_effects":"bad"}"#;
    fs::write(&file.path, damaged).unwrap();
    settings.write_to(&file.path).unwrap();
    assert_eq!(fs::read(&file.backups()[0]).unwrap(), damaged);
}

#[test]
fn out_of_range_setting_cannot_prevent_launch() {
    let file = SettingsFile::new(
        &serde_json::to_vec(&json!({
            "recording_duck_volume": 2.0, "sound_effect_volume": 0.37
        }))
        .unwrap(),
    );
    let settings = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(settings.recording_duck_volume, 0.2);
    assert_eq!(settings.sound_effect_volume, 0.37);
    settings.write_to(&file.path).unwrap();
    assert_eq!(file.backups().len(), 1);
}

#[test]
fn unreadable_file_does_not_block_load_or_get_overwritten() {
    let file = SettingsFile::new(b"{}");
    fs::remove_file(&file.path).unwrap();
    fs::create_dir(&file.path).unwrap();
    assert_eq!(
        AppSettings::load_from(&file.path).unwrap(),
        AppSettings::default()
    );
    // An unreadable file is not a parse error, so launch has no note for it.
    assert!(!matches!(
        AppSettings::load_checked_from(&file.path).unwrap().1,
        Some(LoadIssue::Unparseable(_))
    ));
    assert!(launch_note(&file.path).is_none());
    assert!(AppSettings::default().write_to(&file.path).is_err());
    assert!(file.path.is_dir());
}

#[test]
fn a_managed_lock_reads_off_and_never_rewrites_the_saved_switch() {
    use crate::policy::{Lock, Policy};
    let file = SettingsFile::new(
        br#"{"meetings":{"enabled":true,"summarize_with_apple_intelligence":false,"summarize_with_opencode":true},"labs":{"live_text":true}}"#,
    );
    let policy = Policy::default()
        .with(Lock::Meetings)
        .with(Lock::OpenCodeProcessing)
        .with(Lock::Labs);
    let (mut settings, _) = AppSettings::read_managed_from(&file.path, policy).unwrap();
    assert!(!settings.meetings.enabled);
    assert_eq!(settings.meetings.summaries, MeetingSummaries::Off);
    assert!(!settings.labs.live_text);

    // Saving another change, or the locked switch itself, keeps the file's.
    settings.sound_effects = false;
    settings.meetings.enabled = true;
    settings.write_managed_to(&file.path, policy).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file.path).unwrap()).unwrap();
    assert_eq!(saved["meetings"]["enabled"], json!(true));
    assert_eq!(saved["meetings"]["summaries"], json!("opencode"));
    assert_eq!(saved["labs"]["live_text"], json!(true));
    assert_eq!(saved["sound_effects"], json!(false));

    // Without the policy the user's own choices come back.
    let (unmanaged, _) = AppSettings::read_managed_from(&file.path, Policy::default()).unwrap();
    assert!(unmanaged.meetings.enabled);
    assert!(unmanaged.labs.live_text);
}

/// A file whose Yearly stats switch predates the merge keeps that choice
/// under a managed Labs lock: the lock reads Dictation stats off in memory,
/// but the save must not write the false back with the migration recorded.
#[test]
fn a_managed_lock_saves_a_retired_yearly_stats_choice_as_dictation_stats() {
    use crate::policy::{Lock, Policy};
    let file = SettingsFile::new(br#"{"labs":{"yearly_stats":true}}"#);
    let policy = Policy::default().with(Lock::Labs);
    let (mut settings, _) = AppSettings::read_managed_from(&file.path, policy).unwrap();
    assert!(!settings.labs.history_stats, "the lock reads the lab off");

    settings.sound_effects = false;
    settings.write_managed_to(&file.path, policy).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file.path).unwrap()).unwrap();
    assert_eq!(
        saved["labs"]["history_stats"],
        json!(true),
        "the file's own Yearly stats choice survives the lock"
    );
    assert!(saved["labs"].get("yearly_stats").is_none());
}
/// A file whose annotations switch predates the merge keeps both choices
/// under a managed lock: the lock enforces the merged lab and secondary
/// switch off in memory, but the save writes the migrated values back.
#[test]
fn a_managed_lock_saves_a_retired_annotations_choice_under_merged_console() {
    use crate::policy::{Lock, Policy};
    let policy = Policy::default().with(Lock::Annotate);
    let file = SettingsFile::new(br#"{"labs":{"annotate_console":true}}"#);
    let (mut settings, _) = AppSettings::read_managed_from(&file.path, policy).unwrap();
    assert!(
        settings.labs.console_dictation,
        "annotations turn the merged lab on"
    );
    assert!(
        !settings.labs.annotate_console,
        "DisableAnnotate reads only the secondary switch off"
    );

    settings.sound_effects = false;
    settings.write_managed_to(&file.path, policy).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file.path).unwrap()).unwrap();
    assert_eq!(saved["labs"]["console_dictation"], json!(true));
    assert_eq!(saved["labs"]["annotate_console"], json!(true));
}

/// Labs › Model switch shortcut saves both selections in one write: the saved
/// other model becomes the one that runs, and the one that ran becomes the
/// way back. A reload sees the same pair.
#[test]
fn a_model_switch_swap_saves_both_selections() {
    use crate::app_settings::KeyboardModelChoice;
    use crate::transcription::other_model;
    let file = SettingsFile::new(b"{}");
    let base = AppSettings::load_from(&file.path).unwrap();
    let mut settings = base.clone();
    settings.labs.model_switch_shortcut = true;
    settings.model_switch_other = Some(KeyboardModelChoice {
        model: TranscriptionModelId::ParakeetV3,
        language: "es".into(),
    });
    let before = settings.transcription.clone();
    let plan = other_model::planned(&settings).unwrap().unwrap();
    let mut candidate = settings.clone();
    candidate.model_switch_other = Some(plan.other.clone());
    candidate.remember_transcription(plan.to.clone());
    let saved = base
        .update_at(&candidate, &file.path, Policy::default())
        .unwrap();
    assert_eq!(saved.transcription.model, TranscriptionModelId::ParakeetV3);
    assert_eq!(saved.transcription.language, "es");
    assert_eq!(
        saved.model_switch_other,
        Some(KeyboardModelChoice {
            model: before.model,
            language: before.language,
        })
    );

    let reloaded = AppSettings::load_from(&file.path).unwrap();
    assert_eq!(reloaded.transcription, saved.transcription);
    assert_eq!(reloaded.model_switch_other, saved.model_switch_other);
}
