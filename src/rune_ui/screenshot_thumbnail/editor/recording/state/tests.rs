use super::*;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

const STEM: &str = "Hex Recording 2026-12-18 at 16.19.04";

fn recording() -> EditState {
    EditState::new(STEM, 4_500_000, Vec::new(), 60, Some(AudioSource::Mixed))
}

fn snapshot_hash(snapshot: &OutputSnapshot) -> u64 {
    let mut hasher = DefaultHasher::new();
    snapshot.hash(&mut hasher);
    hasher.finish()
}

fn visibility(bits: u8) -> Visibility {
    Visibility {
        camera: bits & 1 != 0,
        drawing: bits & 2 != 0,
        clicks: bits & 4 != 0,
        shortcuts: bits & 8 != 0,
    }
}

#[test]
fn visibility_distinguishes_all_sixteen_outputs_and_resets_to_capture() {
    use super::super::visibility::Layer;
    use std::collections::HashSet;

    let mut state = recording();
    state.layers = Layers::new(Some(visibility(15)));
    let original = state.output_snapshot();
    let mut snapshots = HashSet::new();
    let mut hashes = HashSet::new();
    for bits in 0..16 {
        for (index, layer) in Layer::ALL.into_iter().enumerate() {
            if bits & (1 << index) == 0 {
                assert!(state.layers.toggle(layer));
            }
        }
        let output = state.output_snapshot();
        assert_eq!(output.visibility(), visibility(bits));
        assert_eq!(output == original, bits == 15);
        assert_eq!(state.is_dirty(), bits != 15);
        assert_eq!(state.layers.needs_clean_preview(), bits != 15);
        assert!(hashes.insert(snapshot_hash(&output)));
        assert!(snapshots.insert(output.clone()));
        state.reset();
        assert!(!state.is_dirty());
        assert_eq!(state.output_snapshot(), original);
        assert_eq!(output.visibility(), visibility(bits));
    }
}

#[test]
fn visibility_only_allows_captured_layers_and_never_enables_baked_only_clips() {
    use super::super::visibility::Layer;

    for captured in std::iter::once(None).chain((0..16).map(|bits| Some(visibility(bits)))) {
        let mut state = recording();
        state.layers = Layers::new(captured);
        assert_eq!(state.layers.baked_only(), captured.is_none());
        assert!(!state.is_dirty());
        for layer in Layer::ALL {
            let available = captured.is_some_and(|mask| mask.contains(layer));
            assert_eq!(state.layers.available(layer), available);
            assert_eq!(state.layers.toggle(layer), available);
        }
        assert_eq!(state.layers.visible(), Visibility::default());
        assert_eq!(state.layers.needs_clean_preview(), captured.is_some());
        state.reset();
        assert_eq!(state.layers.visible(), captured.unwrap_or_default());
        assert!(!state.is_dirty());
    }
}

fn seek_to_frame(state: &mut EditState, index: usize) {
    let first = state.frame_at_us(state.trim_start_us());
    let last = state.frame_at_us(state.trim_end_us() - 1);
    let frame = index.clamp(first, last);
    let at = state
        .frame_time_us(frame)
        .clamp(state.trim_start_us(), state.trim_end_us());
    state.seek_us(at);
}

#[test]
fn starts_clean_with_full_span_and_defaults() {
    let state = recording();
    assert_eq!(state.original_stem(), STEM);
    assert_eq!(state.file_stem(), STEM);
    assert_eq!(state.file_name(), format!("{STEM}.mp4"));
    assert_eq!(state.duration_us(), 4_500_000);
    assert_eq!(state.time_us(), 0);
    assert_eq!(state.trim(), [0, 4_500_000]);
    assert_eq!(state.trim_start_us(), 0);
    assert_eq!(state.trim_end_us(), 4_500_000);
    assert_eq!(state.kept_duration_us(), 4_500_000);
    assert_eq!(state.min_trim_span_us(), MIN_TRIM_SPAN_US);
    assert!(!state.is_dirty());
    assert_eq!(state.speed(), PlaybackSpeed::Normal);
    assert_eq!(state.speed().factor(), 1.0);
    assert!(!state.looping());
    assert!(!state.precision());
    assert_eq!(state.zoom(), 1.0);
    assert_eq!(state.audio_source(), Some(AudioSource::Mixed));
    assert_eq!(state.export_size(), ExportSize::Original);
    assert_eq!(state.export_quality(), ExportQuality::High);
    assert_eq!(MIC_UNITY_GAIN, 100);
    assert_eq!(SYSTEM_UNITY_GAIN, 100);

    let snapshot = state.output_snapshot();
    assert_eq!(snapshot.file_stem(), STEM);
    assert_eq!(snapshot.file_name(), format!("{STEM}.mp4"));
    assert_eq!(snapshot.trim(), [0, 4_500_000]);
    assert_eq!(snapshot.kept_duration_us(), 4_500_000);
    assert_eq!(snapshot.mic_gain(), MIC_UNITY_GAIN);
    assert_eq!(snapshot.system_gain(), SYSTEM_UNITY_GAIN);
    assert_eq!(snapshot.audio_source(), Some(AudioSource::Mixed));
    assert_eq!(snapshot.export_size(), ExportSize::Original);
    assert_eq!(snapshot.export_quality(), ExportQuality::High);
}

#[test]
fn nominal_frame_clock_is_the_fallback_without_timestamps() {
    let state = recording();
    assert_eq!(state.frame_count(), 270);
    assert_eq!(state.frame_time_us(0), 0);
    assert_eq!(state.frame_time_us(1), 16_667);
    assert_eq!(state.frame_time_us(269), 4_483_334);
    assert_eq!(state.frame_span_us(0), [0, 16_667]);
    assert_eq!(state.frame_span_us(268), [4_466_667, 4_483_334]);
    assert_eq!(state.frame_span_us(269), [4_483_334, 4_500_000]);
    assert_eq!(state.frame_at_us(0), 0);
    assert_eq!(state.frame_at_us(16_666), 0);
    assert_eq!(state.frame_at_us(16_667), 1);
    assert_eq!(state.frame_at_us(4_499_999), 269);
    assert_eq!(state.frame_at_us(99_000_000), 269);
    assert_eq!(state.frame_time_us(999), 4_483_334);

    let thirty = EditState::new("thirty", 1_000_000, Vec::new(), 30, None);
    assert_eq!(thirty.frame_count(), 30);
    assert_eq!(thirty.frame_span_us(0), [0, 33_334]);
    assert_eq!(thirty.frame_span_us(29), [966_667, 1_000_000]);

    let no_rate = EditState::new("default", 1_000_000, Vec::new(), 0, None);
    assert_eq!(
        no_rate.frame_count(),
        EditState::new("sixty", 1_000_000, Vec::new(), 60, None).frame_count()
    );
}

#[test]
fn real_presentation_timestamps_drive_frames() {
    let state = EditState::new(
        "pts",
        1_000_000,
        vec![500_000, 0, 200_000, 200_000, 2_000_000],
        30,
        None,
    );
    assert_eq!(state.frame_count(), 3);
    assert_eq!(state.frame_span_us(0), [0, 200_000]);
    assert_eq!(state.frame_span_us(1), [200_000, 500_000]);
    assert_eq!(state.frame_span_us(2), [500_000, 1_000_000]);
    assert_eq!(state.frame_time_us(2), 500_000);
    assert_eq!(state.frame_at_us(0), 0);
    assert_eq!(state.frame_at_us(199_999), 0);
    assert_eq!(state.frame_at_us(200_000), 1);
    assert_eq!(state.frame_at_us(499_999), 1);
    assert_eq!(state.frame_at_us(500_000), 2);
    assert_eq!(state.frame_at_us(900_000), 2);
    assert_eq!(state.frame_at_us(5_000_000), 2);
    assert_eq!(state.frame_time_us(99), 500_000);

    let invalid = EditState::new("invalid", 1_000_000, vec![1_000_000, 9_000_000], 30, None);
    assert_eq!(invalid.frame_count(), 30);
    assert_eq!(invalid.frame_span_us(0), [0, 33_334]);
}

#[test]
fn stepping_and_seeking_use_frames_and_stay_inside_the_trim() {
    let mut state = EditState::new(
        "steps",
        1_000_000,
        vec![0, 200_000, 450_000, 900_000],
        60,
        None,
    );
    state.seek_us(250_000);
    assert_eq!(state.time_us(), 250_000);
    state.step_frames(1);
    assert_eq!(state.time_us(), 450_000);
    state.step_frames(1);
    assert_eq!(state.time_us(), 900_000);
    state.step_frames(1);
    assert_eq!(state.time_us(), 900_000);
    state.step_frames(-2);
    assert_eq!(state.time_us(), 200_000);
    state.step_frames(0);
    assert_eq!(state.time_us(), 200_000);

    state.seek_us(9_000_000);
    assert_eq!(state.time_us(), 1_000_000);
    assert_eq!(state.current_frame(), 3);
    state.step_frames(-1);
    assert_eq!(state.time_us(), 900_000);
    state.step_frames(1);
    assert_eq!(state.time_us(), 900_000);

    state.set_trim_us(100_000, 800_000);
    state.seek_us(0);
    assert_eq!(state.time_us(), 100_000);
    state.step_frames(-1);
    assert_eq!(state.time_us(), 100_000);
    seek_to_frame(&mut state, 99);
    assert_eq!(state.time_us(), 450_000);
    seek_to_frame(&mut state, 0);
    assert_eq!(state.time_us(), 100_000);
}

#[test]
fn seconds_stepping_is_clamped_to_the_trim() {
    let mut state = recording();
    state.seek_us(1_000_000);
    state.step_seconds(2);
    assert_eq!(state.time_us(), 3_000_000);
    state.step_seconds(9);
    assert_eq!(state.time_us(), 4_500_000);
    state.step_seconds(-99);
    assert_eq!(state.time_us(), 0);

    state.set_trim_us(1_000_000, 3_000_000);
    state.seek_us(2_000_000);
    state.step_seconds(5);
    assert_eq!(state.time_us(), 3_000_000);
    state.step_seconds(-5);
    assert_eq!(state.time_us(), 1_000_000);
}

#[test]
fn in_out_respect_the_minimum_span_and_short_clips_cap_it() {
    let mut state = recording();
    seek_to_frame(&mut state, 120);
    assert_eq!(state.time_us(), 2_000_000);
    state.mark_in();
    assert_eq!(state.trim(), [2_000_000, 4_500_000]);
    assert_eq!(state.time_us(), 2_000_000);
    assert!(state.is_dirty());

    seek_to_frame(&mut state, 269);
    state.mark_out();
    assert_eq!(state.trim(), [2_000_000, 4_500_000]);
    assert_eq!(state.time_us(), 4_483_334);

    state.mark_in();
    assert_eq!(state.trim(), [4_400_000, 4_500_000]);
    assert_eq!(state.kept_duration_us(), 100_000);
    assert_eq!(state.time_us(), 4_400_000);

    let mut early = recording();
    seek_to_frame(&mut early, 60);
    assert_eq!(early.time_us(), 1_000_000);
    early.mark_out();
    assert_eq!(early.trim(), [0, 1_016_667]);
    assert_eq!(early.time_us(), 1_000_000);

    let mut short = EditState::new("short", 50_000, Vec::new(), 60, None);
    assert_eq!(short.min_trim_span_us(), 50_000);
    short.set_trim_us(10_000, 40_000);
    assert_eq!(short.trim(), [0, 50_000]);
    seek_to_frame(&mut short, 2);
    short.mark_in();
    assert_eq!(short.trim_start_us(), 0);
    assert_eq!(short.time_us(), 0);
    short.mark_out();
    assert_eq!(short.trim(), [0, 50_000]);
    assert_eq!(short.time_us(), 33_334);
}

#[test]
fn trim_handles_and_range_setters_clamp_together() {
    let mut state = recording();
    state.seek_us(1_500_000);
    state.set_trim_start_us(1_000_000);
    assert_eq!(state.trim(), [1_000_000, 4_500_000]);
    assert_eq!(state.time_us(), 1_000_000);

    state.set_trim_end_us(3_000_000);
    assert_eq!(state.trim(), [1_000_000, 3_000_000]);
    assert_eq!(state.time_us(), 2_983_334);

    state.set_trim_start_us(4_000_000);
    assert_eq!(state.trim(), [2_900_000, 3_000_000]);
    assert_eq!(state.time_us(), 2_900_000);
    state.set_trim_end_us(0);
    assert_eq!(state.trim(), [2_900_000, 3_000_000]);
    state.set_trim_start_us(0);
    assert_eq!(state.trim(), [0, 3_000_000]);
    assert_eq!(state.time_us(), 0);

    state.set_trim_us(3_000_000, 1_000_000);
    assert_eq!(state.trim(), [1_000_000, 3_000_000]);
    assert_eq!(state.time_us(), 1_000_000);
    state.set_trim_us(0, 50_000);
    assert_eq!(state.trim(), [0, 100_000]);
    state.set_trim_us(9_000_000, 4_500_000);
    assert_eq!(state.trim(), [4_400_000, 4_500_000]);
}

#[test]
fn speed_loop_precision_zoom_and_reset() {
    let mut state = recording();
    let base = state.output_snapshot();
    let cycle = [
        (PlaybackSpeed::OneAndHalf, 1.5),
        (PlaybackSpeed::Double, 2.0),
        (PlaybackSpeed::Quarter, 0.25),
        (PlaybackSpeed::Half, 0.5),
        (PlaybackSpeed::Normal, 1.0),
    ];
    for (speed, factor) in cycle {
        state.cycle_speed();
        assert_eq!(state.speed(), speed);
        assert_eq!(state.speed().factor(), factor);
    }
    assert!(!state.is_dirty());

    state.cycle_speed();
    state.toggle_loop();
    state.toggle_precision();
    assert_eq!(state.speed(), PlaybackSpeed::OneAndHalf);
    assert!(state.looping());
    assert!(state.precision());
    state.set_zoom(0.2);
    assert_eq!(state.zoom(), 1.0);
    state.set_zoom(99.0);
    assert_eq!(state.zoom(), 8.0);
    state.set_zoom(f32::NAN);
    assert_eq!(state.zoom(), 1.0);
    state.set_zoom(2.5);
    assert_eq!(state.zoom(), 2.5);
    state.set_zoom(f32::INFINITY);
    assert_eq!(state.zoom(), 1.0);
    state.set_zoom(8.0);
    assert_eq!(state.zoom(), 8.0);
    assert!(state.is_dirty());
    assert_eq!(state.output_snapshot(), base);

    state.set_looping(false);
    assert!(!state.looping());
    state.toggle_loop();
    assert!(state.looping());
    state.set_precision(false);
    assert!(!state.precision());
    state.toggle_precision();
    assert!(state.precision());
    state.set_speed(PlaybackSpeed::Double);
    assert_eq!(state.speed(), PlaybackSpeed::Double);

    state.reset();
    assert_eq!(state.speed(), PlaybackSpeed::Normal);
    assert!(!state.looping());
    assert!(!state.precision());
    assert_eq!(state.zoom(), 1.0);
    assert!(!state.is_dirty());
    assert_eq!(state.output_snapshot(), base);
}

#[test]
fn filenames_are_sanitized_and_empty_names_fall_back() {
    assert_eq!(
        sanitize_file_stem("  clip.final.MP4 ", "fallback"),
        "clip.final"
    );
    assert_eq!(
        sanitize_file_stem("../../etc/passwd", "fallback"),
        "etc-passwd"
    );
    assert_eq!(
        sanitize_file_stem("a/b\\c:d*e?f\"g<h>i|j", "fallback"),
        "a-b-c-d-e-f-g-h-i-j"
    );
    assert_eq!(sanitize_file_stem("bad\0\nname", "fallback"), "bad name");
    assert_eq!(sanitize_file_stem(" .. ", "fallback"), "fallback");
    assert_eq!(sanitize_file_stem("", "  fallback.mp4  "), "fallback");
    assert_eq!(sanitize_file_stem("", ""), DEFAULT_FILE_STEM);
    assert_eq!(sanitize_file_stem("con", "fallback"), "_con");
    assert_eq!(sanitize_file_stem("CON.txt", "fallback"), "_CON.txt");
    assert_eq!(sanitize_file_stem("lpt9", "fallback"), "_lpt9");

    let long = "x".repeat(150);
    assert_eq!(
        sanitize_file_stem(&long, "fallback").chars().count(),
        MAX_FILE_STEM_CHARS
    );
    let unicode = "é".repeat(150);
    let unicode_clean = sanitize_file_stem(&unicode, "fallback");
    assert_eq!(unicode_clean.chars().count(), MAX_FILE_STEM_CHARS);
    assert!(unicode_clean.chars().all(|character| character == 'é'));

    let mut state = EditState::new("  Original.MP4 ", 1_000_000, Vec::new(), 60, None);
    assert_eq!(state.original_stem(), "Original");
    assert_eq!(state.file_stem(), "Original");
    assert!(!state.is_dirty());
    state.set_file_stem("  New Name.mp4 ");
    assert_eq!(state.file_stem(), "New Name");
    assert_eq!(state.file_name(), "New Name.mp4");
    assert!(state.is_dirty());
    state.set_file_stem("../../");
    assert_eq!(state.file_stem(), "Original");
    assert!(!state.is_dirty());
    state.set_file_stem("Original.mp4");
    assert_eq!(state.file_stem(), "Original");
    assert!(!state.is_dirty());
}

#[test]
fn audio_lanes_start_at_unity_and_reset_preserves_the_recorded_mix() {
    let mut state = recording();
    let clean = state.output_snapshot();
    let lanes: Vec<_> = state.audio_lanes().collect();
    assert_eq!(
        lanes,
        vec![
            AudioLane {
                source: AudioSource::Mic,
                enabled: true,
                gain: 100,
                original_gain: 100,
            },
            AudioLane {
                source: AudioSource::System,
                enabled: true,
                gain: 100,
                original_gain: 100,
            },
        ]
    );
    assert_eq!(state.audio_lane(AudioSource::Mic), Some(lanes[0]));
    assert_eq!(state.audio_lane(AudioSource::System), Some(lanes[1]));
    assert_eq!(state.audio_lane(AudioSource::Mixed), None);
    assert_eq!(state.audio_enabled(AudioSource::Mic), Some(true));
    assert_eq!(state.audio_enabled(AudioSource::System), Some(true));
    assert_eq!(state.audio_enabled(AudioSource::Mixed), Some(true));
    assert_eq!(state.audio_gain(AudioSource::Mic), Some(100));
    assert_eq!(state.audio_gain(AudioSource::System), Some(100));
    assert_eq!(state.audio_gain(AudioSource::Mixed), None);
    assert!(!state.is_dirty());
    assert_eq!(clean.mic_gain(), 100);
    assert_eq!(clean.system_gain(), 100);
    assert_eq!(clean.audio_source(), Some(AudioSource::Mixed));

    state.set_audio_gain(AudioSource::Mic, 200);
    assert_eq!(state.audio_gain(AudioSource::Mic), Some(100));
    assert!(!state.is_dirty());
    state.set_audio_gain(AudioSource::Mic, 30);
    state.set_audio_gain(AudioSource::System, 70);
    assert!(state.is_dirty());
    state.set_audio_enabled(AudioSource::Mic, false);
    assert_eq!(
        state.audio_lane(AudioSource::Mic).unwrap().effective_gain(),
        0
    );
    assert_eq!(
        state
            .audio_lane(AudioSource::System)
            .unwrap()
            .effective_gain(),
        70
    );
    assert_eq!(state.audio_source(), Some(AudioSource::Mixed));
    assert_eq!(state.audio_enabled(AudioSource::Mixed), Some(false));

    state.set_audio_gain(AudioSource::Mixed, 40);
    assert_eq!(state.audio_gain(AudioSource::Mic), Some(40));
    assert_eq!(state.audio_gain(AudioSource::System), Some(40));
    state.set_audio_enabled(AudioSource::Mixed, true);
    assert_eq!(state.audio_enabled(AudioSource::Mic), Some(true));
    assert_eq!(state.audio_enabled(AudioSource::System), Some(true));

    state.reset();
    let lanes: Vec<_> = state.audio_lanes().collect();
    assert!(lanes[0].enabled);
    assert_eq!(lanes[0].gain, 100);
    assert!(lanes[1].enabled);
    assert_eq!(lanes[1].gain, 100);
    assert_eq!(state.output_snapshot(), clean);
    assert!(!state.is_dirty());

    let mut silent = EditState::new("silent", 1_000_000, Vec::new(), 60, None);
    assert_eq!(silent.audio_source(), None);
    assert_eq!(silent.audio_lanes().count(), 0);
    assert_eq!(silent.audio_lane(AudioSource::Mic), None);
    assert_eq!(silent.audio_enabled(AudioSource::Mic), None);
    assert_eq!(silent.audio_enabled(AudioSource::Mixed), None);
    silent.set_audio_enabled(AudioSource::Mic, false);
    silent.set_audio_gain(AudioSource::Mic, 10);
    assert!(!silent.is_dirty());

    let mic_only = EditState::new("mic", 1_000_000, Vec::new(), 60, Some(AudioSource::Mic));
    assert_eq!(mic_only.audio_source(), Some(AudioSource::Mic));
    assert_eq!(mic_only.audio_lanes().count(), 1);
    let mic_snapshot = mic_only.output_snapshot();
    assert_eq!(mic_snapshot.audio_source(), Some(AudioSource::Mic));
    assert_eq!(mic_snapshot.mic_gain(), 100);
    assert_eq!(mic_snapshot.system_gain(), 0);

    let system_only = EditState::new(
        "system",
        1_000_000,
        Vec::new(),
        60,
        Some(AudioSource::System),
    );
    assert_eq!(system_only.audio_source(), Some(AudioSource::System));
    assert_eq!(system_only.audio_lanes().count(), 1);
    let system_snapshot = system_only.output_snapshot();
    assert_eq!(system_snapshot.audio_source(), Some(AudioSource::System));
    assert_eq!(system_snapshot.mic_gain(), 0);
    assert_eq!(system_snapshot.system_gain(), 100);
}

#[test]
fn snapshot_uses_effective_audio_gain() {
    let mut state = recording();
    let base = state.output_snapshot();
    state.set_audio_enabled(AudioSource::Mic, false);
    let muted = state.output_snapshot();
    assert_eq!(muted.mic_gain(), 0);
    assert_eq!(muted.system_gain(), 100);
    assert_eq!(muted.audio_source(), Some(AudioSource::System));
    assert!(state.is_dirty());

    state.set_audio_gain(AudioSource::Mic, 10);
    assert_eq!(state.output_snapshot(), muted);
    state.set_audio_enabled(AudioSource::Mic, true);
    assert_ne!(state.output_snapshot(), muted);
    assert_ne!(state.output_snapshot(), base);
    assert_eq!(state.output_snapshot().mic_gain(), 10);
    assert_eq!(state.output_snapshot().system_gain(), 100);
}

#[test]
fn export_size_and_quality_choices_track_and_reset() {
    let mut state = recording();
    let base = state.output_snapshot();
    assert_eq!(
        ExportSize::ALL,
        [
            ExportSize::Original,
            ExportSize::P720,
            ExportSize::P640,
            ExportSize::P480,
        ]
    );
    assert_eq!(ExportSize::Original.long_edge(), None);
    assert_eq!(ExportSize::P720.long_edge(), Some(720));
    assert_eq!(ExportSize::P640.long_edge(), Some(640));
    assert_eq!(ExportSize::P480.long_edge(), Some(480));
    assert_eq!(ExportQuality::Low.index(), 0);
    assert_eq!(ExportQuality::Medium.index(), 1);
    assert_eq!(ExportQuality::Good.index(), 2);
    assert_eq!(ExportQuality::High.index(), 3);
    assert_eq!(ExportQuality::Maximum.index(), 4);

    state.set_export_size(ExportSize::P720);
    assert!(state.is_dirty());
    assert_eq!(state.output_snapshot().export_size(), ExportSize::P720);
    assert_ne!(state.output_snapshot(), base);
    state.reset();
    assert_eq!(state.export_size(), ExportSize::Original);
    assert!(!state.is_dirty());

    state.set_export_quality(ExportQuality::Maximum);
    assert!(state.is_dirty());
    assert_eq!(
        state.output_snapshot().export_quality(),
        ExportQuality::Maximum
    );
    assert_ne!(state.output_snapshot(), base);
    state.reset();
    assert_eq!(state.export_quality(), ExportQuality::High);
    assert!(!state.is_dirty());
    assert_eq!(state.output_snapshot(), base);
}

#[test]
fn output_snapshot_excludes_preview_settings_and_is_immutable() {
    let mut state = recording();
    let snapshot = state.output_snapshot();
    let initial_hash = snapshot_hash(&snapshot);

    state.seek_us(2_345_678);
    state.cycle_speed();
    state.toggle_loop();
    state.toggle_precision();
    state.set_zoom(4.0);
    assert!(state.is_dirty());
    assert_eq!(state.output_snapshot(), snapshot);
    assert_eq!(snapshot_hash(&state.output_snapshot()), initial_hash);

    state.set_file_stem("Renamed");
    assert_ne!(state.output_snapshot(), snapshot);
    assert_eq!(state.output_snapshot().file_name(), "Renamed.mp4");
    let renamed = state.output_snapshot();

    state.set_trim_us(1_000_000, 2_000_000);
    assert_ne!(state.output_snapshot(), renamed);
    assert_eq!(state.output_snapshot().trim(), [1_000_000, 2_000_000]);
    assert_eq!(state.output_snapshot().kept_duration_us(), 1_000_000);
    let trimmed = state.output_snapshot();

    state.set_audio_gain(AudioSource::Mic, 84);
    assert_ne!(state.output_snapshot(), trimmed);
    let mixed = state.output_snapshot();
    state.set_audio_enabled(AudioSource::System, false);
    assert_ne!(state.output_snapshot(), mixed);
    let audio = state.output_snapshot();

    state.set_export_size(ExportSize::P640);
    assert_ne!(state.output_snapshot(), audio);
    let sized = state.output_snapshot();
    state.set_export_quality(ExportQuality::Good);
    assert_ne!(state.output_snapshot(), sized);

    let frozen = state.output_snapshot();
    let frozen_clone = frozen.clone();
    state.reset();
    assert_eq!(frozen, frozen_clone);
    assert_eq!(frozen.file_stem(), "Renamed");
    assert_eq!(frozen.file_name(), "Renamed.mp4");
    assert_eq!(frozen.trim(), [1_000_000, 2_000_000]);
    assert_eq!(frozen.kept_duration_us(), 1_000_000);
    assert_eq!(frozen.mic_gain(), 84);
    assert_eq!(frozen.system_gain(), 0);
    assert_eq!(frozen.audio_source(), Some(AudioSource::Mic));
    assert_eq!(frozen.export_size(), ExportSize::P640);
    assert_eq!(frozen.export_quality(), ExportQuality::Good);
    assert_ne!(state.output_snapshot(), frozen);
    assert_eq!(state.output_snapshot(), snapshot);
    assert_eq!(state.time_us(), 0);

    let mut replayed = recording();
    replayed.seek_us(999_999);
    replayed.set_zoom(8.0);
    assert_eq!(snapshot_hash(&replayed.output_snapshot()), initial_hash);
}
