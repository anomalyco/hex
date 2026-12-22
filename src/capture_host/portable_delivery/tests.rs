#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::fs;
use std::time::{Duration, UNIX_EPOCH};

use super::*;
use crate::history::captures::{CaptureDraft, CaptureKind, CaptureStore, CaptureWord};
use scrawl_capture::model::{RgbaFrame, ScrawlBundle};

const MOVIE: &[u8] = include_bytes!("../../../tests/fixtures/media/rgbw.mp4");
const MANIFEST: &[u8] = include_bytes!("../../../tests/fixtures/annotations/marked-v1.json");

fn temp_base(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let base = std::env::temp_dir().join(format!(
        "hex-portable-delivery-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    base
}

fn staging_name(stamp: u128) -> String {
    format!(
        "{stamp}-{:032x}.{}",
        0x0123_4567_89ab_cdef_0123_4567_89ab_cdefu128,
        scrawl_capture::bundle::EXTENSION
    )
}

fn write_wav(path: &Path, samples: &[i16], rate: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for sample in samples {
        writer.write_sample(*sample).unwrap();
    }
    writer.finalize().unwrap();
}

fn bundle_fixture(
    base: &Path,
    video: Option<&[u8]>,
    declare_audio: bool,
    audio: Option<&[i16]>,
    mic: Option<&[i16]>,
) -> PathBuf {
    let dir = base
        .join(".clip-staging")
        .join(staging_name(1_700_000_000_000));
    fs::create_dir_all(&dir).unwrap();
    let mut manifest: ScrawlBundle = serde_json::from_slice(MANIFEST).unwrap();
    manifest.audio = declare_audio.then(|| "audio.wav".to_owned());
    if let Some(bytes) = video {
        fs::write(dir.join("recording.mp4"), bytes).unwrap();
    }
    if let Some(samples) = audio {
        write_wav(&dir.join("audio.wav"), samples, 16_000);
    }
    if let Some(samples) = mic {
        write_wav(&dir.join("mic.wav"), samples, 48_000);
    }
    scrawl_capture::bundle::publish(&dir, &manifest).unwrap();
    dir
}

fn settings(folder: &Path) -> ScreenshotSettings {
    ScreenshotSettings {
        folder: Some(folder.to_path_buf()),
        record_save_file: true,
        record_copy_file: false,
        record_quick_access: false,
        record_open_editor: false,
        ..ScreenshotSettings::default()
    }
}

fn fixed_now() -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(1_700_000_000_000)
}

fn deliver_with_mux(
    bundle: &Path,
    settings: &ScreenshotSettings,
    now: SystemTime,
    mux_audio: impl FnOnce(&Path, &Path, &Path, i64) -> bool,
    copy_file: impl FnOnce(&Path) -> bool,
) -> DeliveryReport {
    deliver_with_hooks(bundle, settings, now, mux_audio, copy_file, |_| {})
}

fn deliver_fallback(
    bundle: &Path,
    settings: &ScreenshotSettings,
    now: SystemTime,
    copy_file: impl FnOnce(&Path) -> bool,
) -> DeliveryReport {
    deliver_with_mux(bundle, settings, now, |_, _, _, _| false, copy_file)
}

fn contact_sheet_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let frame = RgbaFrame::new(0, width, height, rgba.repeat((width * height) as usize));
    scrawl_capture::render::encode_png(&frame).unwrap()
}

fn history_bundle(base: &Path, manifest: &ScrawlBundle, sheet: Option<&[u8]>) -> PathBuf {
    let dir = base
        .join(".clip-staging")
        .join(staging_name(1_700_000_000_000));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("recording.mp4"), MOVIE).unwrap();
    if let Some(bytes) = sheet {
        fs::write(dir.join(&manifest.contact_sheet), bytes).unwrap();
    }
    scrawl_capture::bundle::publish(&dir, manifest).unwrap();
    dir
}

#[test]
fn saves_playable_movie_and_audio_sidecar_and_cleans_staging() {
    let base = temp_base("save-audio");
    let bundle = bundle_fixture(&base, Some(MOVIE), true, Some(&[1, 2, 3, 4]), None);
    let expected_audio = fs::read(bundle.join("audio.wav")).unwrap();
    let folder = base.join("exports");
    let report = deliver_fallback(&bundle, &settings(&folder), fixed_now(), |_| {
        panic!("copy not requested")
    });
    assert!(!report.failed(), "{:?}", report.failures);
    assert!(report.saved);
    assert!(!report.copied);
    assert!(report.staging_removed);
    assert!(!bundle.exists());
    let movie = report.movie.unwrap();
    let audio = report.audio.unwrap();
    assert_eq!(movie.parent().unwrap(), folder);
    assert_eq!(fs::read(&movie).unwrap(), MOVIE);
    assert_eq!(fs::read(&audio).unwrap(), expected_audio);
    let movie_name = movie.file_name().unwrap().to_string_lossy();
    let audio_name = audio.file_name().unwrap().to_string_lossy();
    assert!(movie_name.starts_with("Hex Recording "));
    assert!(movie_name.ends_with(".mp4"));
    assert_eq!(audio_name, movie_name.replace(".mp4", ".wav"));
    assert!(report.notes.contains(&NOTE_AUDIO_SIDECAR_ONLY));
    let left: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 2, "no partial files remain: {left:?}");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn silent_recording_exports_movie_without_sidecar() {
    let base = temp_base("silent");
    let bundle = bundle_fixture(&base, Some(MOVIE), false, None, None);
    let folder = base.join("exports");
    let report = deliver_fallback(&bundle, &settings(&folder), fixed_now(), |_| false);
    assert!(!report.failed());
    assert!(report.saved && report.staging_removed);
    assert!(report.audio.is_none());
    assert!(!report.notes.contains(&NOTE_AUDIO_SIDECAR_ONLY));
    assert!(report.movie.as_ref().unwrap().is_file());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn prefers_native_mic_sidecar_and_never_overwrites_collisions() {
    let base = temp_base("collision");
    let folder = base.join("exports");
    fs::create_dir_all(&folder).unwrap();
    let now = fixed_now();
    let stem = recording_stem(now);
    let existing_movie = folder.join(format!("{stem}.mp4"));
    fs::write(&existing_movie, b"existing-movie").unwrap();
    let bundle = bundle_fixture(
        &base,
        Some(MOVIE),
        true,
        Some(&[1, 2, 3, 4]),
        Some(&[9, 8, 7, 6]),
    );
    let expected_mic = fs::read(bundle.join("mic.wav")).unwrap();
    let report = deliver_fallback(&bundle, &settings(&folder), now, |_| false);
    assert!(!report.failed());
    let movie = report.movie.unwrap();
    let audio = report.audio.unwrap();
    assert_eq!(
        movie.file_name().unwrap().to_string_lossy(),
        format!("{stem} (2).mp4")
    );
    assert_eq!(
        audio.file_name().unwrap().to_string_lossy(),
        format!("{stem} (2).wav")
    );
    assert_eq!(fs::read(&existing_movie).unwrap(), b"existing-movie");
    assert_eq!(fs::read(&audio).unwrap(), expected_mic);

    // An existing audio sidecar alone also moves both outputs to the next name.
    let base2 = temp_base("collision-audio");
    let folder2 = base2.join("exports");
    fs::create_dir_all(&folder2).unwrap();
    let existing_audio = folder2.join(format!("{stem}.wav"));
    fs::write(&existing_audio, b"existing-audio").unwrap();
    let bundle2 = bundle_fixture(&base2, Some(MOVIE), true, Some(&[5, 6]), None);
    let report2 = deliver_fallback(&bundle2, &settings(&folder2), now, |_| false);
    assert!(!report2.failed());
    assert_eq!(
        report2
            .movie
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy(),
        format!("{stem} (2).mp4")
    );
    assert_eq!(
        report2
            .audio
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy(),
        format!("{stem} (2).wav")
    );
    assert_eq!(fs::read(&existing_audio).unwrap(), b"existing-audio");
    let _ = fs::remove_dir_all(&base);
    let _ = fs::remove_dir_all(&base2);
}

#[test]
fn copy_file_uses_the_exported_movie_and_reports_failures() {
    let base = temp_base("copy");
    let bundle = bundle_fixture(&base, Some(MOVIE), true, Some(&[1, 2]), None);
    let folder = base.join("exports");
    let mut config = settings(&folder);
    config.record_copy_file = true;
    let copied = RefCell::new(Vec::new());
    let report = deliver_fallback(&bundle, &config, fixed_now(), |path| {
        copied.borrow_mut().push(path.to_path_buf());
        true
    });
    assert!(!report.failed());
    assert!(report.copied);
    let movie = report.movie.clone().unwrap();
    assert_eq!(*copied.borrow(), vec![movie.clone()]);
    assert!(movie.is_file());
    assert!(report.staging_removed);
    assert!(!bundle.exists());

    let base2 = temp_base("copy-fail");
    let bundle2 = bundle_fixture(&base2, Some(MOVIE), true, Some(&[1, 2]), None);
    let folder2 = base2.join("exports");
    let mut config2 = settings(&folder2);
    config2.record_copy_file = true;
    let report2 = deliver_fallback(&bundle2, &config2, fixed_now(), |_| false);
    assert!(report2.failures.contains(&FAIL_COPY_FAILED));
    assert!(report2.failed());
    assert!(report2.saved);
    assert!(!report2.copied);
    assert!(report2.movie.as_ref().unwrap().is_file());
    assert!(report2.audio.as_ref().unwrap().is_file());
    assert!(report2.staging_removed);
    assert!(!bundle2.exists());
    let _ = fs::remove_dir_all(&base);
    let _ = fs::remove_dir_all(&base2);
}

#[test]
fn quick_access_and_editor_are_notes_while_unsupported_configs_preserve_staging() {
    let base = temp_base("settings");
    let bundle = bundle_fixture(&base, Some(MOVIE), true, Some(&[1, 2]), None);
    let folder = base.join("exports");
    let mut config = settings(&folder);
    config.record_quick_access = true;
    config.record_open_editor = true;
    let report = deliver_fallback(&bundle, &config, fixed_now(), |_| false);
    assert!(!report.failed());
    assert!(report.saved && report.staging_removed);
    assert!(report.notes.contains(&NOTE_QUICK_ACCESS_UNAVAILABLE));
    assert!(report.notes.contains(&NOTE_OPEN_EDITOR_UNAVAILABLE));
    assert!(report.notes.contains(&NOTE_AUDIO_SIDECAR_ONLY));

    let base2 = temp_base("save-off");
    let bundle2 = bundle_fixture(&base2, Some(MOVIE), true, Some(&[1, 2]), None);
    let folder2 = base2.join("exports");
    let mut config2 = settings(&folder2);
    config2.record_save_file = false;
    config2.record_copy_file = true;
    config2.record_quick_access = true;
    let report2 = deliver_fallback(&bundle2, &config2, fixed_now(), |_| {
        panic!("copy must not run without a saved file")
    });
    assert!(report2.failed());
    assert!(report2.failures.contains(&FAIL_SAVE_OFF_UNSUPPORTED));
    assert!(report2.notes.contains(&NOTE_COPY_REQUIRES_SAVE));
    assert!(report2.notes.contains(&NOTE_QUICK_ACCESS_UNAVAILABLE));
    assert!(report2.movie.is_none() && report2.audio.is_none());
    assert!(
        bundle2.is_dir(),
        "staging preserved, never silently dropped"
    );
    assert!(!folder2.exists());
    assert!(!report2.staging_removed);
    let _ = fs::remove_dir_all(&base);
    let _ = fs::remove_dir_all(&base2);
}

#[test]
fn failed_saves_keep_staging_and_do_not_touch_existing_files() {
    for (name, video, declare_audio, code) in [
        ("missing-movie", None, false, FAIL_MOVIE_MISSING),
        (
            "not-mp4",
            Some(&b"not an mp4 movie"[..]),
            false,
            FAIL_MOVIE_NOT_PLAYABLE,
        ),
        ("missing-audio", Some(MOVIE), true, FAIL_AUDIO_UNREADABLE),
    ] {
        let base = temp_base(name);
        let bundle = bundle_fixture(&base, video, declare_audio, None, None);
        let folder = base.join("exports");
        let report = deliver_fallback(&bundle, &settings(&folder), fixed_now(), |_| false);
        assert_eq!(report.failures, vec![code], "{name}");
        assert!(!report.saved);
        assert!(bundle.is_dir(), "{name}: staging kept");
        assert!(!report.staging_removed);
        assert!(
            !folder.exists() || fs::read_dir(&folder).unwrap().count() == 0,
            "{name}: no export"
        );
        let _ = fs::remove_dir_all(&base);
    }

    let base = temp_base("folder-fail");
    let bundle = bundle_fixture(&base, Some(MOVIE), true, Some(&[1, 2]), None);
    let blocker = base.join("not-a-folder");
    fs::write(&blocker, b"existing").unwrap();
    let report = deliver_fallback(&bundle, &settings(&blocker), fixed_now(), |_| false);
    assert_eq!(report.failures, vec![FAIL_FOLDER_UNAVAILABLE]);
    assert!(bundle.is_dir());
    assert_eq!(fs::read(&blocker).unwrap(), b"existing");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn non_staging_bundles_and_exports_inside_staging_are_never_deleted() {
    let base = temp_base("durable");
    let durable = base.join("1700000000000-0123456789abcdef0123456789abcdef.hexannotation");
    fs::create_dir_all(&durable).unwrap();
    let mut manifest: ScrawlBundle = serde_json::from_slice(MANIFEST).unwrap();
    manifest.audio = None;
    fs::write(durable.join("recording.mp4"), MOVIE).unwrap();
    scrawl_capture::bundle::publish(&durable, &manifest).unwrap();
    let folder = base.join("exports");
    let report = deliver_fallback(&durable, &settings(&folder), fixed_now(), |_| false);
    assert!(!report.failed());
    assert!(report.saved);
    assert!(!report.staging_removed);
    assert!(durable.is_dir(), "durable bundle never removed");

    let base2 = temp_base("inside-export");
    let bundle = bundle_fixture(&base2, Some(MOVIE), true, Some(&[1, 2]), None);
    let inside = bundle.join("exports");
    let report = deliver_fallback(&bundle, &settings(&inside), fixed_now(), |_| false);
    assert!(!report.failed());
    assert!(report.saved);
    assert!(!report.staging_removed);
    assert!(bundle.is_dir());
    assert!(report.movie.as_ref().unwrap().is_file());
    assert!(report.audio.as_ref().unwrap().is_file());
    let _ = fs::remove_dir_all(&base);
    let _ = fs::remove_dir_all(&base2);
}

#[test]
fn recording_stem_formats_utc() {
    assert_eq!(
        recording_stem(fixed_now()),
        "Hex Recording 2023-11-14 at 22.13.20 UTC"
    );
}

#[test]
fn manifest_video_offset_becomes_a_matching_audio_offset() {
    assert_eq!(audio_offset_from_manifest(0), 0);
    assert_eq!(audio_offset_from_manifest(120), -120);
    assert_eq!(audio_offset_from_manifest(u64::MAX), i64::MIN + 1);
}

#[test]
fn mux_embeds_audio_uses_manifest_offset_and_removes_staging() {
    let base = temp_base("mux");
    let bundle = bundle_fixture(&base, Some(MOVIE), true, Some(&[3, 2, 1]), None);
    let folder = base.join("exports");
    let observed_offset = RefCell::new(None);
    let observed_wav = RefCell::new(None);
    let expected_wav = scrawl_capture::bundle::load_bundle_in(None, &bundle)
        .unwrap()
        .0
        .join("audio.wav");
    let report = deliver_with_mux(
        &bundle,
        &settings(&folder),
        fixed_now(),
        |movie, wav, output, offset| {
            assert_eq!(fs::read(movie).unwrap(), MOVIE);
            *observed_offset.borrow_mut() = Some(offset);
            *observed_wav.borrow_mut() = Some(wav.to_path_buf());
            fs::write(output, b"\0\0\0\x18ftypmuxed-movie").unwrap();
            true
        },
        |_| false,
    );
    assert!(!report.failed(), "{:?}", report.failures);
    assert!(report.saved);
    assert!(report.audio_embedded);
    assert!(report.audio.is_none());
    assert!(!report.notes.contains(&NOTE_AUDIO_SIDECAR_ONLY));
    assert!(!report.notes.contains(&NOTE_AUDIO_MUX_UNAVAILABLE));
    assert_eq!(*observed_offset.borrow(), Some(-120));
    assert_eq!(
        observed_wav.borrow().as_deref(),
        Some(expected_wav.as_path())
    );
    let movie = report.movie.unwrap();
    assert_eq!(fs::read(&movie).unwrap(), b"\0\0\0\x18ftypmuxed-movie");
    assert!(report.staging_removed);
    assert!(!bundle.exists());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn mux_failure_or_invalid_output_falls_back_to_wav_with_note() {
    for invalid_output in [None, Some(false)] {
        let base = temp_base("mux-fallback");
        let bundle = bundle_fixture(&base, Some(MOVIE), true, Some(&[4, 5, 6]), None);
        let expected_audio = fs::read(bundle.join("audio.wav")).unwrap();
        let folder = base.join("exports");
        let report = deliver_with_mux(
            &bundle,
            &settings(&folder),
            fixed_now(),
            |_, _, output, _| match invalid_output {
                None => false,
                Some(false) => {
                    fs::write(output, b"not a movie").unwrap();
                    true
                }
                Some(true) => true,
            },
            |_| false,
        );
        assert!(!report.failed(), "{:?}", report.failures);
        assert!(report.saved);
        assert!(!report.audio_embedded);
        let audio = report.audio.expect("WAV fallback");
        assert_eq!(fs::read(&audio).unwrap(), expected_audio);
        assert_eq!(fs::read(report.movie.as_ref().unwrap()).unwrap(), MOVIE);
        assert!(report.notes.contains(&NOTE_AUDIO_MUX_UNAVAILABLE));
        assert!(report.notes.contains(&NOTE_AUDIO_SIDECAR_ONLY));
        assert!(report.staging_removed);
        assert!(!bundle.exists());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
        let _ = fs::remove_dir_all(&base);
    }
}

#[test]
fn silent_audio_is_not_exported_or_muxed() {
    let base = temp_base("silent-mic");
    let bundle = bundle_fixture(&base, Some(MOVIE), true, Some(&[0, 0, 0]), None);
    let folder = base.join("exports");
    let report = deliver_with_mux(
        &bundle,
        &settings(&folder),
        fixed_now(),
        |_, _, _, _| panic!("silent audio must not be muxed"),
        |_| false,
    );
    assert!(!report.failed(), "{:?}", report.failures);
    assert!(report.saved);
    assert!(!report.audio_embedded);
    assert!(report.audio.is_none());
    assert!(!report.notes.contains(&NOTE_AUDIO_SIDECAR_ONLY));
    assert!(!report.notes.contains(&NOTE_AUDIO_MUX_UNAVAILABLE));
    assert!(report.staging_removed);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    assert!(report.movie.as_ref().unwrap().is_file());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn silent_mic_prefers_audible_manifest_audio() {
    let base = temp_base("mic-silent");
    let bundle = bundle_fixture(
        &base,
        Some(MOVIE),
        true,
        Some(&[7, 6, 5]),
        Some(&[0, 0, 0, 0]),
    );
    let folder = base.join("exports");
    let observed_wav = RefCell::new(None);
    let expected_wav = scrawl_capture::bundle::load_bundle_in(None, &bundle)
        .unwrap()
        .0
        .join("audio.wav");
    let report = deliver_with_mux(
        &bundle,
        &settings(&folder),
        fixed_now(),
        |_, wav, output, _| {
            *observed_wav.borrow_mut() = Some(wav.to_path_buf());
            fs::write(output, MOVIE).unwrap();
            true
        },
        |_| false,
    );
    assert!(!report.failed(), "{:?}", report.failures);
    assert!(report.audio_embedded);
    assert_eq!(
        observed_wav.borrow().as_deref(),
        Some(expected_wav.as_path())
    );
    assert!(report.staging_removed);
    assert!(!bundle.exists());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn successful_delivery_records_a_history_draft_with_scaled_thumbnail() {
    let base = temp_base("history");
    let mut manifest: ScrawlBundle = serde_json::from_slice(MANIFEST).unwrap();
    manifest.audio = None;
    manifest.duration_ms = 3_200;
    manifest.video_offset_ms = 120;
    manifest.transcript.text = "  Move this  ".into();
    manifest.transcript.words = vec![
        scrawl_capture::model::WordTiming {
            t0: 100,
            t1: 200,
            text: "Move".into(),
        },
        scrawl_capture::model::WordTiming {
            t0: 700,
            t1: 1_050,
            text: "this".into(),
        },
    ];
    let sheet = contact_sheet_png(800, 600, [10, 20, 30, 255]);
    let bundle = history_bundle(&base, &manifest, Some(&sheet));
    let folder = base.join("exports");
    let recorded = RefCell::new(None);
    let report = deliver_with_hooks(
        &bundle,
        &settings(&folder),
        fixed_now(),
        |_, _, _, _| false,
        |_| false,
        |draft| *recorded.borrow_mut() = Some(draft),
    );
    assert!(!report.failed(), "{:?}", report.failures);
    assert!(report.saved && report.staging_removed);
    let draft = recorded.into_inner().expect("history draft recorded");
    let movie = report.movie.clone().unwrap();
    assert_eq!(draft.kind, CaptureKind::Recording);
    assert_eq!(draft.file, movie);
    assert_eq!(draft.size, [400, 300]);
    assert_eq!(draft.duration_ms, 3_200);
    assert_eq!(draft.words, "Move this");
    assert_eq!(
        draft.timed,
        vec![
            CaptureWord {
                t0: 0,
                t1: 80,
                text: "Move".into(),
            },
            CaptureWord {
                t0: 580,
                t1: 930,
                text: "this".into(),
            },
        ]
    );
    let thumb = scrawl_capture::render::decode_png(std::io::Cursor::new(&draft.thumbnail_png))
        .expect("valid PNG thumbnail");
    assert_eq!((thumb.width, thumb.height), (240, 180));
    assert!(thumb.width.max(thumb.height) <= crate::history::captures::THUMB_PX);
    assert_eq!(&thumb.rgba[..4], &[10u8, 20, 30, 255][..]);

    let store_base = temp_base("history-store");
    let mut store = CaptureStore::open(store_base.join("captures"));
    let now_ms = 1_700_000_000_000;
    let thumbnail = draft.thumbnail_png.clone();
    let id = store.record(draft, now_ms).unwrap();
    let listed = store.list("", now_ms);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].kind, CaptureKind::Recording);
    assert_eq!(listed[0].file, movie);
    assert_eq!(listed[0].words, "Move this");
    assert_eq!(listed[0].duration_ms, 3_200);
    assert_eq!(fs::read(store.thumbnail(id)).unwrap(), thumbnail);
    let _ = fs::remove_dir_all(&base);
    let _ = fs::remove_dir_all(&store_base);
}

#[test]
fn missing_contact_sheet_still_records_history_with_empty_thumbnail() {
    let base = temp_base("history-no-sheet");
    let mut manifest: ScrawlBundle = serde_json::from_slice(MANIFEST).unwrap();
    manifest.audio = None;
    manifest.transcript.text = "   ".into();
    let bundle = history_bundle(&base, &manifest, None);
    let folder = base.join("exports");
    let recorded = RefCell::new(None);
    let report = deliver_with_hooks(
        &bundle,
        &settings(&folder),
        fixed_now(),
        |_, _, _, _| false,
        |_| false,
        |draft| *recorded.borrow_mut() = Some(draft),
    );
    assert!(!report.failed(), "{:?}", report.failures);
    assert!(report.saved);
    let draft = recorded.into_inner().expect("history draft recorded");
    assert!(draft.thumbnail_png.is_empty());
    assert_eq!(draft.words, "Move this");
    assert_eq!(draft.timed.len(), 2);
    assert_eq!(draft.file, report.movie.unwrap());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn small_contact_sheet_keeps_its_png_bytes() {
    let base = temp_base("history-small-sheet");
    let mut manifest: ScrawlBundle = serde_json::from_slice(MANIFEST).unwrap();
    manifest.audio = None;
    let sheet = contact_sheet_png(120, 80, [1, 2, 3, 255]);
    let bundle = history_bundle(&base, &manifest, Some(&sheet));
    let folder = base.join("exports");
    let recorded = RefCell::new(None);
    let report = deliver_with_hooks(
        &bundle,
        &settings(&folder),
        fixed_now(),
        |_, _, _, _| false,
        |_| false,
        |draft| *recorded.borrow_mut() = Some(draft),
    );
    assert!(!report.failed(), "{:?}", report.failures);
    let draft = recorded.into_inner().expect("history draft recorded");
    assert_eq!(draft.thumbnail_png, sheet);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn failed_save_does_not_record_history() {
    let base = temp_base("history-save-off");
    let bundle = bundle_fixture(&base, Some(MOVIE), false, None, None);
    let folder = base.join("exports");
    let mut config = settings(&folder);
    config.record_save_file = false;
    let report = deliver_with_hooks(
        &bundle,
        &config,
        fixed_now(),
        |_, _, _, _| false,
        |_| false,
        |_: CaptureDraft| panic!("a failed delivery must not record history"),
    );
    assert!(report.failed());
    assert!(report.failures.contains(&FAIL_SAVE_OFF_UNSUPPORTED));
    assert!(!report.saved);
    assert!(bundle.is_dir());
    let _ = fs::remove_dir_all(&base);
}

#[cfg(target_os = "linux")]
#[test]
fn linux_mux_stream_copies_video_and_encodes_aac_with_offsets() {
    let strings = |offset| -> Vec<String> {
        linux_mux_args(
            Path::new("movie.mp4"),
            Path::new("audio.wav"),
            Path::new("out.mp4"),
            offset,
        )
        .into_iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
    };
    let args = strings(-120);
    let pair = |flag: &str| {
        let at = args.iter().position(|arg| arg == flag).unwrap();
        args[at + 1].as_str()
    };
    assert_eq!(pair("-c:v"), "copy");
    assert_eq!(pair("-c:a"), "aac");
    assert_eq!(pair("-f"), "mp4");
    assert!(args.iter().any(|arg| arg == "+faststart"));
    assert!(args.iter().any(|arg| arg == "-shortest"));
    assert_eq!(args[args.len() - 1], "out.mp4");
    assert_eq!(pair("-af"), "atrim=start=0.120,asetpts=PTS-STARTPTS,apad");
    let delayed = strings(250);
    let at = delayed.iter().position(|arg| arg == "-af").unwrap();
    assert_eq!(delayed[at + 1], "adelay=250:all=1,apad");
    let zero = strings(0);
    let at = zero.iter().position(|arg| arg == "-af").unwrap();
    assert_eq!(zero[at + 1], "apad");
}

/// Opt-in real ffmpeg/ffprobe check:
/// `HEX_TEST_PORTABLE_MUX=1 cargo nextest run ... capture_host::portable_delivery`.
#[cfg(target_os = "linux")]
#[test]
fn real_linux_ffmpeg_mux_embeds_aac_and_syncs_streams() {
    use std::process::Stdio;

    if std::env::var("HEX_TEST_PORTABLE_MUX").ok().as_deref() != Some("1") {
        return;
    }
    let base = temp_base("real-linux-mux");
    let samples: Vec<i16> = (0..16_000)
        .map(|i| {
            let phase = std::f64::consts::TAU * 440.0 * f64::from(i) / 16_000.0;
            (phase.sin() * 8_000.0) as i16
        })
        .collect();
    // Move the synthetic one-second RGBW fixture onto disk as recording.mp4,
    // with a generated one-second microphone WAV beside it.
    let bundle = bundle_fixture(&base, Some(MOVIE), true, Some(&samples), None);
    let folder = base.join("exports");
    let report = deliver_with_mux(
        &bundle,
        &settings(&folder),
        fixed_now(),
        |movie, wav, output, offset| linux_mux(movie, wav, output, offset).is_ok(),
        |_| false,
    );
    assert!(!report.failed(), "{:?}", report.failures);
    assert!(report.saved);
    assert!(report.audio_embedded);
    assert!(report.audio.is_none());
    assert!(report.staging_removed);
    assert!(!report.notes.contains(&NOTE_AUDIO_MUX_UNAVAILABLE));
    let movie = report.movie.unwrap();

    let output = crate::desktop::background_process::command("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_streams",
            "-show_format",
        ])
        .arg(&movie)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .expect("ffprobe must run when HEX_TEST_PORTABLE_MUX=1");
    assert!(output.status.success(), "ffprobe failed on muxed movie");
    let probe: serde_json::Value = serde_json::from_slice(&output.stdout).expect("ffprobe JSON");
    let streams = probe["streams"].as_array().expect("streams");
    let video = streams
        .iter()
        .find(|stream| stream["codec_type"] == "video")
        .expect("video stream");
    let audio = streams
        .iter()
        .find(|stream| stream["codec_type"] == "audio")
        .expect("audio stream");
    assert_eq!(video["codec_name"], "h264");
    assert_eq!(audio["codec_name"], "aac");
    assert_eq!(audio["channels"], 1);

    let seconds = |value: &serde_json::Value, fallback: f64| {
        value
            .as_str()
            .and_then(|text| text.parse::<f64>().ok())
            .or_else(|| value.as_f64())
            .unwrap_or(fallback)
    };
    let video_duration = seconds(&video["duration"], 0.0);
    let audio_duration = seconds(&audio["duration"], 0.0);
    let format_duration = seconds(&probe["format"]["duration"], 0.0);
    assert!(
        (video_duration - 1.0).abs() < 0.2,
        "video duration {video_duration}"
    );
    assert!(
        (format_duration - 1.0).abs() < 0.2,
        "format duration {format_duration}"
    );
    assert!(
        (audio_duration - 1.0).abs() < 0.2,
        "padded audio duration {audio_duration}"
    );
    let video_start = seconds(&video["start_time"], 0.0);
    let audio_start = seconds(&audio["start_time"], 0.0);
    assert!(video_start.abs() < 0.05, "video start {video_start}");
    assert!(audio_start.abs() < 0.05, "audio start {audio_start}");
    let _ = fs::remove_dir_all(&base);
}
