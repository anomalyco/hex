//! Retired key names and the capabilities each key needs.

/// Keys that were replaced, and what replaced them.
pub const RETIRED: &[(&str, &str)] = &[
    (
        "meetings.summarize_with_apple_intelligence",
        "meetings.summaries mac",
    ),
    (
        "meetings.summarize_with_opencode",
        "meetings.summaries opencode",
    ),
    (
        "labs.stop_when_call_ends",
        "meetings.stop_when_call_ends true",
    ),
    (
        "labs.meeting_descriptive_filenames",
        "meetings.export.descriptive_filenames true",
    ),
    ("labs.meeting_notes_file", "meetings.export.notes_file true"),
    ("labs.expire_meeting_audio", "meetings.audio_retention week"),
    ("labs.yearly_stats", "labs.history_stats true"),
    ("labs.cleanup_tagger", "clean_up_what_i_say true"),
    ("labs.cleanup_tagger_v2", "clean_up_what_i_say true"),
    ("labs.screen_vocabulary", "screen_vocabulary true"),
    ("labs.learn_from_corrections", "learn_from_corrections true"),
    ("labs.meeting_speaker_names", "meetings.speaker_names true"),
    ("labs.live_chapters", "meetings.live_chapters true"),
    ("labs.sidebar_search", "labs.new_settings_window true"),
    ("labs.settings_rows", "labs.new_settings_window"),
    ("labs.settings_rows_icons", "labs.new_settings_window_icons"),
    (
        "labs.settings_rows_agents_done",
        "labs.new_settings_window_agents_done",
    ),
];

/// Settings that act only where Hex has a capability (by its
/// `rune_ui::capabilities` name), the same one that shows their row in the
/// window. The first matching prefix decides.
pub const NEEDS: &[(&str, &str)] = &[
    ("meetings.calendar.", "calendar"),
    ("meetings.speaker_names", "meeting_speaker_names"),
    ("labs.meet_app_speaker_names", "meeting_speaker_names"),
    ("labs.speaker_voice_names", "meeting_speaker_names"),
    ("meetings.", "meetings"),
    ("labs.meeting_shortcut", "meetings"),
    ("labs.meeting_lifecycle_events", "meetings"),
    ("labs.meeting_tags", "meetings"),
    ("labs.meeting_summary_long_wait", "meetings"),
    ("labs.meeting_retranscribe", "meetings"),
    ("labs.speaker_diarization", "meetings"),
    ("labs.stop_any_call_recording", "meetings"),
    ("labs.meeting_api_status", "meetings"),
    ("labs.meeting_microphone_mute", "meetings"),
    ("labs.meeting_pause", "meetings"),
    ("labs.meeting_import_cli", "meetings"),
    ("labs.meeting_exclude_dictation", "meetings"),
    ("labs.meeting_radar", "meetings"),
    ("labs.hide_meeting_menu_bar_timer", "meetings"),
    ("experimental.hex_microphone", "fun"),
    ("typed_text_hotkey", "typed_text"),
    ("show_dock_icon", "dock_icon"),
    ("screen_vocabulary", "screen_vocabulary"),
    ("learn_from_corrections", "learn_from_corrections"),
    ("labs.hide_menu_bar_icon", "dock_icon"),
    ("labs.app_model_switching", "app_model_switching"),
    ("keyboard_model_switching.", "keyboard_model_switching"),
    ("enable_on_launch", "listener_control"),
    ("share_dictation_shortcut", "share_shortcut"),
    // Screen recording controls whose backend is ScreenCaptureKit or the
    // video editor on macOS; Windows and Linux record with fixed encoding
    // and audio sources and save directly to `screenshots.folder`.
    ("screenshots.scale_to_1x", "recording_options"),
    ("screenshots.max_resolution", "recording_options"),
    ("screenshots.frame_rate", "recording_options"),
    ("screenshots.quality", "recording_options"),
    ("screenshots.record_codec", "recording_options"),
    ("screenshots.export_size", "recording_options"),
    ("screenshots.export_folder", "recording_options"),
    ("screenshots.record_kind", "recording_options"),
    ("screenshots.record_system_audio", "recording_options"),
    ("screenshots.record_quick_access", "recording_options"),
    ("screenshots.record_open_editor", "recording_options"),
];

/// The capability `key` needs, if any.
pub fn needs(key: &str) -> Option<&'static str> {
    NEEDS
        .iter()
        .find(|(prefix, _)| key == *prefix || key.starts_with(prefix))
        .map(|(_, capability)| *capability)
}
