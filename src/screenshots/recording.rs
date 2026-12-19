//! A Screenshots recording once written: the recorded movie and its sound
//! tracks live in Annotate's staging bundle, separate from the delivery
//! pipeline's private owner-only backing. The pipeline muxes once into that
//! backing, exports it as "Hex Recording … .mp4" when asked, copies the movie
//! URL, shows a card from the first frame, and opens the video editor when
//! selected. If muxing or a requested save fails, the staging bundle is kept
//! as the only recoverable original with audio; when Save is off it is kept
//! too if muxing failed, otherwise cleaned after a successful delivery. Kept
//! staging bundles are bounded by the 24 hour recovery sweep in `staging`,
//! and live or finishing bundles are protected from it.

use std::path::{Path, PathBuf};

use super::after_capture::{self, MoviePlan, MoviePoster, MovieWrite};
use crate::capture_host::staging;
use crate::rune_ui::screenshot_thumbnail::Taken;
use crate::rune_ui::screenshot_thumbnail::editor::clip;

/// Startup cleanup hook for `screenshots.rs` (next to
/// `artifact::reconcile_startup()`): bounds abandoned failed recording
/// bundles to the 24 hour recovery window without creating the staging root
/// or starting a worker when none exist.
pub(super) fn cleanup_abandoned_startup() {
    staging::startup();
}

/// The capture host's hook for each written recording, on its finishing
/// thread: the movie is delivered and the card read on a thread of its own.
pub(super) fn written(bundle: PathBuf) {
    let live = staging::DeliveryLive::protect(bundle.clone());
    let spawned = std::thread::Builder::new()
        .name("hex-recording-card".into())
        .spawn(move || {
            let _live = live;
            let delivered = show(&bundle);
            if delivered.is_err() {
                tracing::warn!(
                    code = "recording_delivery_failed",
                    "could not deliver the recording"
                );
                crate::feedback::play(crate::feedback::Tone::Error);
            }
            staging::after_delivery(&bundle);
        });
    if spawned.is_err() {
        tracing::warn!(
            code = "recording_worker_failed",
            "could not deliver the recording"
        );
        staging::ensure_sweeper();
    }
}

/// The final backing's length in bytes. A missing or unreadable size is left
/// unknown, and symlinks and non-files never count as the recording.
fn final_file_bytes(path: &Path) -> Option<u64> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    metadata.is_file().then_some(metadata.len())
}

fn show(bundle: &Path) -> anyhow::Result<()> {
    use scrawl_capture::helper::{self, FrameTimes};
    let (recorded, words) = clip::recorded(bundle)?;
    let settings = crate::app_settings::screenshot_settings();
    let folder = settings.folder();
    let plan = MoviePlan::from_settings(&settings);
    anyhow::ensure!(plan.any_action(), "no recording output is enabled");
    let save_requested = plan.save;
    let in_staging = staging::is_clip_staging(bundle);
    let sound = sound(bundle);
    // Read the recorded area before possibly cleaning up the staging bundle.
    let (display_id, screen, capture) = recorded_area(bundle);
    let runtime = after_capture::system_runtime()?;
    let report = after_capture::deliver_movie(
        &runtime,
        plan,
        &folder,
        words.clone(),
        |path| write_movie(&recorded, &sound, path),
        |path| {
            let probe = helper::probe(path)?;
            let duration_ms = probe.duration_ms;
            let bytes = final_file_bytes(path);
            let audio_tracks = probe.audio_tracks;
            let frame = helper::frames(path, FrameTimes::At(&[0]), super::SHARP_PX)?
                .into_iter()
                .next()
                .ok_or_else(|| anyhow::anyhow!("the recording has no frames"))?;
            let sharp = super::sharp(frame.width, frame.height, &frame.rgba);
            let (width, height, small) =
                super::shrink(frame.width, frame.height, &frame.rgba, super::THUMB_PX);
            let display_scale = {
                use scrawl_capture::screens;
                let displays = screens::displays();
                display_id
                    .and_then(|id| displays.iter().find(|d| d.id == id))
                    .map_or(2.0_f32, |d| (d.scale as f32).clamp(1.0, 3.0))
            };
            let poster_scale = poster_scale([frame.width, frame.height], capture, display_scale);
            Ok(MoviePoster {
                taken: Taken {
                    path: path.to_path_buf(),
                    width,
                    height,
                    rgba: small,
                    sharp,
                    full_size: Some([frame.width, frame.height]),
                    scale: poster_scale,
                    display_id,
                    screen,
                    capture,
                },
                duration_ms,
                bytes,
                audio_tracks,
            })
        },
    )?;
    if report.all_failed() {
        anyhow::bail!("recording was not delivered ({})", report.failed_actions());
    }
    for failure in &report.failures {
        tracing::warn!(
            artifact = %report.artifact_id,
            action = failure.action.id(),
            "recording action failed"
        );
    }
    let remove_staging = staging_can_be_removed(
        in_staging,
        save_requested,
        report.export.is_some(),
        report.mux_failed,
    );
    if remove_staging && staging::remove_staging_bundle(bundle).is_err() {
        tracing::warn!(
            artifact = %report.artifact_id,
            code = "staging_cleanup_failed",
            "could not clean up recording staging"
        );
    }
    tracing::info!(
        artifact = %report.artifact_id,
        saved = report.export.is_some(),
        mux_failed = report.mux_failed,
        staging_kept = in_staging && !remove_staging,
        "recording delivered"
    );
    Ok(())
}

/// The staging bundle holds the original movie and its separate audio tracks.
/// It may be deleted only after delivery succeeded with the audio included and,
/// when saving was requested, the export exists. Save off still cleans up a
/// successful silent-free delivery; mux failure always keeps the audio source.
fn staging_can_be_removed(
    staging: bool,
    save_requested: bool,
    exported: bool,
    mux_failed: bool,
) -> bool {
    staging && !mux_failed && (!save_requested || exported)
}

/// How many of the poster's pixels make a point, so the editor opens the
/// recording at the size it was on screen: the pixels across the area it
/// recorded, where the manifest gives one. A small Retina area is then as
/// sharp as it was, rather than twice its size and soft. Without the area, a
/// poster past the strip's frames is taken to be the display's own pixels.
fn poster_scale([width, height]: [u32; 2], area: Option<[f32; 4]>, display_scale: f32) -> f32 {
    match area {
        Some([_, _, points, _]) if points >= 1.0 => (width as f32 / points).clamp(1.0, 3.0),
        _ if width.max(height) > clip::FRAME_PX => display_scale,
        _ => 1.0,
    }
}

/// The display a recording was made on (its id and point size), and the area
/// it recorded there, from its bundle's manifest: where its card flies in
/// from. The display under the pointer, and no area, when the manifest
/// doesn't say.
fn recorded_area(bundle: &Path) -> (Option<u32>, (f32, f32), Option<[f32; 4]>) {
    use scrawl_capture::screens;
    let frame = capture_core::Manifest::read(bundle)
        .ok()
        .and_then(|manifest| {
            manifest
                .sources
                .iter()
                .find(|source| source.error.is_none())
                .map(|source| source.frame)
        });
    let displays = screens::displays();
    let placed = frame.and_then(|frame| {
        let centre = [frame.x + frame.width * 0.5, frame.y + frame.height * 0.5];
        let display = &displays[screens::index_at(&displays, centre)?];
        let [x, y] = screens::to_local(display.frame, [frame.x, frame.y]);
        let screen = (display.frame[2] as f32, display.frame[3] as f32);
        Some((
            display.id,
            screen,
            [x as f32, y as f32, frame.width as f32, frame.height as f32],
        ))
    });
    match placed {
        Some((id, screen, area)) => (Some(id), screen, Some(area)),
        None => {
            let (id, screen) = super::display_under_pointer();
            (id, screen, None)
        }
    }
}

/// An audio file the bundle kept beside the movie, and where its time zero
/// sits after the movie's start (before it when negative).
#[derive(Debug, PartialEq)]
struct Sound {
    file: PathBuf,
    offset_ms: i64,
}

/// The sound a recording kept: the microphone's `audio.wav` (sample 0 is
/// the capture's start, `videoOffsetMs` before the movie's first frame)
/// unless it is all silence, as with no microphone, and the computer's
/// audio unless nothing played, placed by the times `capture.json` gives it
/// and the movie.
fn sound(bundle: &Path) -> Vec<Sound> {
    sound_with(bundle, computer_audio_heard)
}

/// [`sound`], with `computer_heard` saying whether a computer audio file
/// holds anything but silence.
fn sound_with(bundle: &Path, computer_heard: impl Fn(&Path) -> bool) -> Vec<Sound> {
    let read = |name: &str| -> Option<serde_json::Value> {
        serde_json::from_slice(&std::fs::read(bundle.join(name)).ok()?).ok()
    };
    let mut sound = Vec::new();
    let mic = scrawl_capture::bundle::read_manifest(bundle)
        .ok()
        .and_then(|m| Some((m.audio?, m.video_offset_ms as i64)))
        .or_else(|| {
            if bundle.join(scrawl_capture::bundle::MANIFEST).exists() {
                return None;
            }
            let scrawl = read("scrawl.json")?;
            let name = scrawl["audio"].as_str()?.to_owned();
            (!name.is_empty()
                && Path::new(&name)
                    .components()
                    .all(|p| matches!(p, std::path::Component::Normal(_))))
            .then(|| (name, scrawl["videoOffsetMs"].as_i64().unwrap_or(0)))
        });
    if let Some((name, offset)) = mic {
        let native_mic = bundle.join("mic.wav");
        let file = if native_mic.is_file() && heard(&native_mic) {
            Some(native_mic)
        } else {
            let fallback = bundle.join(name);
            heard(&fallback).then_some(fallback)
        };
        if let Some(file) = file {
            sound.push(Sound {
                file,
                offset_ms: -offset,
            });
        }
    }
    if let Some(manifest) = read("capture.json")
        && let Some(video) = manifest["sources"][0]["start_ns"].as_i64()
        && let Some(files) = manifest["files"].as_array()
    {
        for entry in files {
            if entry["kind"]["type"] == "system_audio"
                && let (Some(name), Some(start)) =
                    (entry["name"].as_str(), entry["start_ns"].as_i64())
            {
                let file = bundle.join(name);
                // Nothing played: a track of silence would only cost the save a
                // pass over the whole movie to mix it in.
                if !computer_heard(&file) {
                    tracing::info!("left the computer's silent audio out of the recording");
                    continue;
                }
                sound.push(Sound {
                    file,
                    offset_ms: (start - video) / 1_000_000,
                });
            }
        }
    }
    sound
}

/// Whether a 16-bit WAV holds anything but silence: a capture with no
/// microphone, or one that delivered nothing, is all zeros.
fn heard(wav: &Path) -> bool {
    louder_than(wav, 1)
}

/// The computer's audio with nothing playing, once through AAC: no sample
/// past -75 dBFS (measured takes sat at -91 dB), of 16 bits' 32768.
const COMPUTER_SILENCE: u16 = 5;

/// Whether the computer's audio file holds anything but silence, by its
/// loudest sample. One that can't be read is kept: the mix decides.
fn computer_audio_heard(file: &Path) -> bool {
    let wav = file.with_extension("level.wav");
    let exported = scrawl_capture::helper::export_audio(file, &wav);
    let heard = match &exported {
        Ok(()) => louder_than(&wav, COMPUTER_SILENCE),
        Err(_) => {
            tracing::warn!(
                code = "audio_level_failed",
                "could not measure the computer's audio; keeping it"
            );
            true
        }
    };
    let _ = std::fs::remove_file(&wav);
    heard
}

/// Whether any sample of a 16-bit WAV is further from zero than `floor`.
fn louder_than(wav: &Path, floor: u16) -> bool {
    hound::WavReader::open(wav).is_ok_and(|mut reader| {
        reader
            .samples::<i16>()
            .any(|sample| sample.is_ok_and(|sample| sample.unsigned_abs() > floor))
    })
}

/// Writes the movie into a reserved private path, mixing `sound` when it
/// has audio. A mix that fails falls back to the silent copy and reports
/// `mux_failed` so the delivery runner can sound the error tone while still
/// delivering the silent movie.
fn write_movie(movie: &Path, sound: &[Sound], path: &Path) -> anyhow::Result<MovieWrite> {
    let mut mux_failed = false;
    if !sound.is_empty() {
        let audio: Vec<_> = sound
            .iter()
            .map(|sound| scrawl_capture::helper::MuxAudio {
                file: &sound.file,
                offset_ms: sound.offset_ms,
            })
            .collect();
        match scrawl_capture::helper::mux(movie, &audio, path) {
            Ok(()) => return Ok(MovieWrite { mux_failed: false }),
            Err(_) => {
                tracing::warn!(
                    code = "recording_mux_failed",
                    "could not mix the recording's sound in; saving it silent"
                );
                let _ = std::fs::remove_file(path);
                mux_failed = true;
            }
        }
    }
    std::fs::copy(movie, path)?;
    Ok(MovieWrite { mux_failed })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_cleanup_respects_save_off_and_keeps_failed_mux_or_save_original() {
        assert!(!staging_can_be_removed(true, true, true, true));
        assert!(!staging_can_be_removed(true, true, false, false));
        assert!(!staging_can_be_removed(true, false, false, true));
        assert!(staging_can_be_removed(true, false, false, false));
        assert!(staging_can_be_removed(true, true, true, false));
        assert!(!staging_can_be_removed(false, true, true, false));
    }

    #[test]
    fn write_movie_copies_the_silent_source_and_exports_never_overwrite() {
        let root = std::env::temp_dir().join(format!("hex-recording-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("exports");
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("recorded.mp4");
        std::fs::write(&source, b"movie").unwrap();
        let private = root.join("private.mp4");
        let write = write_movie(&source, &[], &private).unwrap();
        assert!(!write.mux_failed);
        assert_eq!(std::fs::read(&private).unwrap(), b"movie");
        let first = crate::screenshots::save::copy_recording(&folder, &private).unwrap();
        let second = crate::screenshots::save::copy_recording(&folder, &private).unwrap();
        let name = first.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("Hex Recording ") && name.ends_with(".mp4"),
            "{name}"
        );
        assert_ne!(first, second);
        assert_eq!(std::fs::read(&second).unwrap(), b"movie");
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn wav(path: &Path, samples: &[i16]) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for sample in samples {
            writer.write_sample(*sample).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn final_size_is_read_only_from_regular_files() {
        let dir = std::env::temp_dir().join(format!("hex-recording-bytes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let movie = dir.join("recording.mp4");
        std::fs::write(&movie, b"final").unwrap();
        assert_eq!(final_file_bytes(&movie), Some(5));
        assert_eq!(final_file_bytes(&dir), None);
        assert_eq!(final_file_bytes(&dir.join("missing.mp4")), None);
        #[cfg(unix)]
        {
            let link = dir.join("link.mp4");
            std::os::unix::fs::symlink(&movie, &link).unwrap();
            assert_eq!(final_file_bytes(&link), None);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_recording_opens_at_the_size_it_was_on_screen() {
        // A small Retina area: two pixels a point, not one.
        let area = Some([40.0, 60.0, 400.0, 300.0]);
        assert_eq!(poster_scale([800, 600], area, 2.0), 2.0);
        // The same area at 1×, and a large one shrunk to a max resolution.
        assert_eq!(poster_scale([400, 300], area, 2.0), 1.0);
        assert_eq!(
            poster_scale([1280, 720], Some([0.0, 0.0, 2560.0, 1440.0]), 2.0),
            1.0
        );
        // A 5K display's poster is shrunk to 2560 pixels: one a point.
        assert_eq!(
            poster_scale([2560, 1440], Some([0.0, 0.0, 2560.0, 1440.0]), 2.0),
            1.0
        );
        // No area in the manifest: the display's scale past the strip's frames.
        assert_eq!(poster_scale([2452, 1326], None, 2.0), 2.0);
        assert_eq!(poster_scale([800, 600], None, 2.0), 1.0);
    }

    #[test]
    fn computer_audio_under_minus_75_dbfs_is_silence() {
        let dir = std::env::temp_dir().join(format!("hex-recording-level-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let level = dir.join("level.wav");
        // -75 dBFS is 5.8 of 32768: what AAC leaves of digital silence stays under it.
        assert!((32_768.0 * 10f64.powf(-75.0 / 20.0) - 5.8).abs() < 0.1);
        wav(&level, &[0, 1, -2, 5, -5, 0]);
        assert!(!louder_than(&level, COMPUTER_SILENCE));
        // The microphone's floor is lower: its WAV never went through a codec.
        assert!(heard(&level));
        wav(&level, &[0, 1, -6, 0]);
        assert!(
            louder_than(&level, COMPUTER_SILENCE),
            "a quiet -74 dBFS tone"
        );
        assert!(!louder_than(&dir.join("missing.wav"), COMPUTER_SILENCE));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_recording_keeps_the_microphone_it_heard_and_the_computer_audio_on_its_clock() {
        let bundle =
            std::env::temp_dir().join(format!("hex-recording-sound-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&bundle);
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(
            bundle.join("scrawl.json"),
            r#"{"video":"recording.mp4","videoOffsetMs":142,"audio":"audio.wav"}"#,
        )
        .unwrap();
        std::fs::write(
            bundle.join("capture.json"),
            r#"{"sources":[{"start_ns":5000000000}],"files":[
                {"name":"recording.mp4","kind":{"type":"video","source":0},"start_ns":5000000000},
                {"name":"system.m4a","kind":{"type":"system_audio"},"start_ns":4980000000}]}"#,
        )
        .unwrap();
        // No microphone: the timeline padded it with silence.
        wav(&bundle.join("audio.wav"), &[0; 1600]);
        let computer = Sound {
            file: bundle.join("system.m4a"),
            offset_ms: -20,
        };
        let sound = |bundle: &Path| sound_with(bundle, |_| true);
        assert_eq!(sound(&bundle), [computer]);
        // Nothing played and no microphone: no sound, so the save is a copy
        // rather than a pass over the whole movie to mix silence in.
        assert_eq!(sound_with(&bundle, |_| false), []);
        wav(&bundle.join("audio.wav"), &[0, 40, -40, 0]);
        // The microphone it heard still goes in, without the silent track.
        assert_eq!(
            sound_with(&bundle, |_| false),
            [Sound {
                file: bundle.join("audio.wav"),
                offset_ms: -142,
            }]
        );
        let heard = sound(&bundle);
        assert_eq!(
            heard[0],
            Sound {
                file: bundle.join("audio.wav"),
                offset_ms: -142,
            }
        );
        assert_eq!(heard.len(), 2);
        // When a native-rate mic.wav sidecar exists and isn't silence, prefer it over 16 kHz audio.wav.
        let spec_48k = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w48 = hound::WavWriter::create(bundle.join("mic.wav"), spec_48k).unwrap();
        for s in [0_i16, 120, -120, 0] {
            w48.write_sample(s).unwrap();
        }
        w48.finalize().unwrap();
        let heard_hq = sound(&bundle);
        assert_eq!(
            heard_hq[0],
            Sound {
                file: bundle.join("mic.wav"),
                offset_ms: -142,
            }
        );
        let hex_bundle = bundle.with_extension(scrawl_capture::bundle::EXTENSION);
        let _ = std::fs::remove_dir_all(&hex_bundle);
        std::fs::create_dir_all(&hex_bundle).unwrap();
        let fixture: scrawl_capture::model::ScrawlBundle = serde_json::from_slice(include_bytes!(
            "../../tests/fixtures/annotations/marked-v1.json"
        ))
        .unwrap();
        scrawl_capture::bundle::publish(&hex_bundle, &fixture).unwrap();
        wav(&hex_bundle.join("audio.wav"), &[0, 60, -60, 0]);
        assert_eq!(
            sound(&hex_bundle),
            [Sound {
                file: hex_bundle.join("audio.wav"),
                offset_ms: -(fixture.video_offset_ms as i64),
            }]
        );
        std::fs::remove_dir_all(&hex_bundle).unwrap();
        std::fs::remove_dir_all(&bundle).unwrap();
    }
}
