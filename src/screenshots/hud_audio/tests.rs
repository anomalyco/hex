//! Synthetic-only HUD audio tests: no real microphones, screen capture, or
//! playback. PCM fixtures exercise host-time alignment, disabled digital
//! silence, stereo/rate preservation, bounded notices, and real peak meters.

#![allow(
    clippy::needless_range_loop,
    reason = "PCM fixture assertions compare absolute frame indices"
)]

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use crate::audio::CaptureInstant;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudInputChannel, HudLevelFrame, HudMeterChannel, HudStatus,
};
use scrawl_capture::audio::pcm16;

use super::meter::PeakMeter;
use super::model::{
    ERR_MIC_LOST, LEVEL_FRESH_NS, LiveAudioConfig, LiveFlags, MIC_FILE_NAME, MicSource,
    SYSTEM_FILE_NAME,
};
use super::notice::NoticeSender;
use super::session::LiveSession;
use super::timeline::{PaddedTrack, frame_at};
use super::worker::LiveAudio;
use crate::capture_host::{AudioTimeline, CaptureAudio, CaptureSinkClosed};

const RATE: u32 = 48_000;
const ANCHOR_NS: u64 = 1_000_000_000;

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "hex-hud-audio-{name}-{}-{}",
        std::process::id(),
        ANCHOR_NS
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn at(anchor_ns: u64, frame: usize, rate: u32) -> CaptureInstant {
    let ns = anchor_ns + (frame as u128 * 1_000_000_000 / u128::from(rate)) as u64;
    CaptureInstant::from_nanos(ns)
}

fn sine(frame: usize, rate: u32, freq: f32, amp: f32) -> f32 {
    let t = frame as f32 / rate as f32;
    (std::f32::consts::TAU * freq * t).sin() * amp
}

fn read_wav(path: &std::path::Path) -> (hound::WavSpec, Vec<i16>) {
    let mut reader = hound::WavReader::open(path).unwrap();
    let spec = reader.spec();
    let samples = reader
        .samples::<i16>()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    (spec, samples)
}

fn read_sidecar(dir: &std::path::Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(dir.join("hud_audio.json")).unwrap()).unwrap()
}

#[allow(clippy::too_many_arguments, reason = "test PCM span fixture")]
fn push_mono(
    track: &mut PaddedTrack,
    anchor_ns: u64,
    start: usize,
    end: usize,
    rate: u32,
    freq: f32,
    amp: f32,
) {
    let mut frame = start;
    while frame < end {
        let next = (frame + 480).min(end);
        let samples: Vec<f32> = (frame..next).map(|i| sine(i, rate, freq, amp)).collect();
        track
            .push(&samples, rate, at(anchor_ns, next, rate))
            .unwrap();
        frame = next;
    }
}

#[test]
fn padded_mic_track_aligns_enabled_windows_and_writes_disabled_silence() {
    let dir = temp_dir("mic-align");
    let path = dir.join(MIC_FILE_NAME);
    let anchor = CaptureInstant::from_nanos(ANCHOR_NS);
    let mut track = PaddedTrack::new(
        path.clone(),
        MIC_FILE_NAME,
        HudMeterChannel::Microphone,
        1,
        anchor,
    );
    // Initially off: no file before enable and audio.
    assert!(!path.exists());
    track.begin(at(ANCHOR_NS, 48_000, RATE)).unwrap();
    assert!(!path.exists());
    // First enabled window starts at 1.0 s with 87 ms open latency.
    push_mono(
        &mut track,
        ANCHOR_NS,
        48_000 + 4_176,
        140_000,
        RATE,
        220.0,
        0.25,
    );
    // Close at 3.0 s; a queued chunk crossing the boundary is trimmed exactly.
    track.begin_close(at(ANCHOR_NS, 144_000, RATE));
    let crossing: Vec<f32> = (140_000..144_500)
        .map(|i| sine(i, RATE, 220.0, 0.25))
        .collect();
    track
        .push(&crossing, RATE, at(ANCHOR_NS, 144_500, RATE))
        .unwrap();
    track.end(at(ANCHOR_NS, 144_000, RATE)).unwrap();
    // Re-enable at 4.0 s with 121 ms open latency, then stop at 4.5 s.
    track.begin(at(ANCHOR_NS, 192_000, RATE)).unwrap();
    push_mono(
        &mut track,
        ANCHOR_NS,
        192_000 + 5_808,
        216_000,
        RATE,
        220.0,
        0.25,
    );
    track.begin_close(at(ANCHOR_NS, 216_000, RATE));
    track.end(at(ANCHOR_NS, 216_000, RATE)).unwrap();
    let summary = track.finish(at(ANCHOR_NS, 288_000, RATE)).unwrap().unwrap();
    assert_eq!(summary.sample_rate, RATE);
    assert_eq!(summary.channels, 1);
    assert_eq!(summary.duration_frames, 288_000);
    assert_eq!(summary.anchor_ns, ANCHOR_NS);
    let gaps: Vec<(u64, u64)> = summary
        .gaps
        .iter()
        .map(|gap| (gap.start_ms, gap.end_ms))
        .collect();
    assert_eq!(gaps, vec![(3_000, 4_121), (4_500, 6_000)]);
    let (spec, samples) = read_wav(&path);
    assert_eq!(spec.sample_rate, RATE);
    assert_eq!(spec.channels, 1);
    assert_eq!(spec.bits_per_sample, 16);
    assert_eq!(samples.len(), 288_000);
    let first = 52_176..144_000;
    let second = 197_808..216_000;
    for frame in 0..288_000 {
        let expected = if first.contains(&frame) || second.contains(&frame) {
            pcm16(sine(frame, RATE, 220.0, 0.25))
        } else {
            0
        };
        assert_eq!(samples[frame], expected, "frame {frame}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn padded_track_preserves_44100_mic_rate_and_rejects_rate_changes() {
    let dir = temp_dir("mic-44100");
    let path = dir.join(MIC_FILE_NAME);
    let anchor = CaptureInstant::from_nanos(ANCHOR_NS);
    let mut track = PaddedTrack::new(
        path.clone(),
        MIC_FILE_NAME,
        HudMeterChannel::Microphone,
        1,
        anchor,
    );
    track.begin(anchor).unwrap();
    let frames = 4_410; // 100 ms at 44.1 kHz
    let samples: Vec<f32> = (0..frames).map(|i| sine(i, 44_100, 330.0, 0.4)).collect();
    track
        .push(&samples, 44_100, at(ANCHOR_NS, frames, 44_100))
        .unwrap();
    // A rate change is rejected rather than rewriting/appending a bad header.
    let changed = track.push(&[0.1; 480], RATE, at(ANCHOR_NS, frames + 480, RATE));
    assert_eq!(changed.unwrap_err().code, "audio_format_changed");
    let summary = track.finish(at(ANCHOR_NS, 8_820, 44_100)).unwrap().unwrap();
    assert_eq!(summary.sample_rate, 44_100);
    let (spec, read) = read_wav(&path);
    assert_eq!(spec.sample_rate, 44_100);
    assert_eq!(read.len(), 8_820);
    for frame in 0..8_820 {
        let expected = if frame < frames {
            pcm16(sine(frame, 44_100, 330.0, 0.4))
        } else {
            0
        };
        assert_eq!(read[frame], expected, "frame {frame}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn padded_system_track_is_stereo_anchored_and_silent_after_disable() {
    let dir = temp_dir("system-stereo");
    let path = dir.join(SYSTEM_FILE_NAME);
    let anchor = CaptureInstant::from_nanos(ANCHOR_NS);
    let mut track = PaddedTrack::new(
        path.clone(),
        SYSTEM_FILE_NAME,
        HudMeterChannel::SystemAudio,
        2,
        anchor,
    );
    // Never enabled: finish writes nothing.
    assert!(
        track
            .finish(at(ANCHOR_NS, 240_000, RATE))
            .unwrap()
            .is_none()
    );
    assert!(!path.exists());
    track.begin(at(ANCHOR_NS, 48_000, RATE)).unwrap();
    let start = 50_400; // 1.0 s + 50 ms open latency
    let end = 50_880;
    let mut stereo = Vec::with_capacity((end - start) * 2);
    for frame in start..end {
        stereo.push(sine(frame, RATE, 660.0, 0.5));
        stereo.push(sine(frame, RATE, 440.0, -0.25));
    }
    track.push(&stereo, RATE, at(ANCHOR_NS, end, RATE)).unwrap();
    assert!(path.exists());
    track.begin_close(at(ANCHOR_NS, 168_000, RATE));
    track.end(at(ANCHOR_NS, 168_000, RATE)).unwrap();
    let summary = track.finish(at(ANCHOR_NS, 240_000, RATE)).unwrap().unwrap();
    assert_eq!(summary.sample_rate, RATE);
    assert_eq!(summary.channels, 2);
    assert_eq!(summary.duration_frames, 240_000);
    let (spec, read) = read_wav(&path);
    assert_eq!(spec.sample_rate, RATE);
    assert_eq!(spec.channels, 2);
    assert_eq!(read.len(), 240_000 * 2);
    for frame in 0..240_000 {
        let (left, right) = if (start..end).contains(&frame) {
            (
                pcm16(sine(frame, RATE, 660.0, 0.5)),
                pcm16(sine(frame, RATE, 440.0, -0.25)),
            )
        } else {
            (0, 0)
        };
        assert_eq!(read[frame * 2], left, "left frame {frame}");
        assert_eq!(read[frame * 2 + 1], right, "right frame {frame}");
    }
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn overlapping_replayed_chunks_never_duplicate_or_shift_frames() {
    let dir = temp_dir("overlap");
    let path = dir.join(MIC_FILE_NAME);
    let anchor = CaptureInstant::from_nanos(ANCHOR_NS);
    let mut track = PaddedTrack::new(
        path.clone(),
        MIC_FILE_NAME,
        HudMeterChannel::Microphone,
        1,
        anchor,
    );
    track.begin(anchor).unwrap();
    let first: Vec<f32> = (100..200).map(|frame| frame as f32 / 1000.0).collect();
    track.push(&first, RATE, at(ANCHOR_NS, 200, RATE)).unwrap();
    // Overlaps 150..200 with different values; only the new 200..250 tail lands.
    let second: Vec<f32> = (150..250)
        .map(|frame| frame as f32 / 1000.0 + 0.5)
        .collect();
    track.push(&second, RATE, at(ANCHOR_NS, 250, RATE)).unwrap();
    let summary = track.finish(at(ANCHOR_NS, 250, RATE)).unwrap().unwrap();
    assert_eq!(summary.duration_frames, 250);
    let (_, read) = read_wav(&path);
    assert_eq!(read.len(), 250);
    assert!(read[..100].iter().all(|&sample| sample == 0));
    for frame in 100..200 {
        assert_eq!(read[frame], pcm16(frame as f32 / 1000.0), "frame {frame}");
    }
    for frame in 200..250 {
        assert_eq!(
            read[frame],
            pcm16(frame as f32 / 1000.0 + 0.5),
            "frame {frame}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn enabled_without_any_audio_writes_no_file() {
    let dir = temp_dir("empty");
    let path = dir.join(MIC_FILE_NAME);
    let anchor = CaptureInstant::from_nanos(ANCHOR_NS);
    let mut track = PaddedTrack::new(
        path.clone(),
        MIC_FILE_NAME,
        HudMeterChannel::Microphone,
        1,
        anchor,
    );
    track.begin(anchor).unwrap();
    track.end(at(ANCHOR_NS, 48_000, RATE)).unwrap();
    assert!(track.finish(at(ANCHOR_NS, 96_000, RATE)).unwrap().is_none());
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(frame_at(anchor, at(ANCHOR_NS, 96_000, RATE), RATE), 96_000);
}

#[test]
fn peak_meter_reports_five_real_dc_free_bars_and_expires_stale_pcm() {
    let mut mic = PeakMeter::new(RATE);
    let mut system = PeakMeter::new(RATE);
    let mut through_ns = 0_u64;
    for chunk in 0..14 {
        let start = chunk * 480;
        let mic_samples: Vec<f32> = (start..start + 480)
            .map(|i| 0.10 + sine(i, RATE, 220.0, 0.20))
            .collect();
        let mut stereo = Vec::with_capacity(960);
        for i in start..start + 480 {
            let value = sine(i, RATE, 660.0, 0.50);
            stereo.push(value);
            stereo.push(value);
        }
        through_ns = ((start + 480) as u128 * 1_000_000_000 / u128::from(RATE)) as u64;
        mic.push_mono(&mic_samples, RATE, through_ns);
        system.push_stereo(&stereo, RATE, through_ns);
    }
    let fresh = through_ns + 50_000_000;
    let mic_peaks = mic.peaks(fresh);
    let system_peaks = system.peaks(fresh);
    for bar in 0..5 {
        assert!(
            (mic_peaks[bar] - 0.20).abs() < 0.03,
            "mic bar {bar}: {}",
            mic_peaks[bar]
        );
        assert!(
            (system_peaks[bar] - 0.50).abs() < 0.05,
            "system bar {bar}: {}",
            system_peaks[bar]
        );
    }
    // No PCM arrived for more than 250 ms: levels decay to zero, never stale.
    let stale = through_ns + LEVEL_FRESH_NS + 1;
    assert_eq!(mic.peaks(stale), [0.0; 5]);
    assert_eq!(system.peaks(stale), [0.0; 5]);
    // Feeding silence clears the old window instead of retaining loud peaks.
    let silence = vec![0.0_f32; 6_720];
    let next = stale + 1;
    mic.push_mono(&silence, RATE, next);
    assert_eq!(mic.peaks(next + 1), [0.0; 5]);
    // Rate change resets the ring instead of mixing rates.
    let mut other = PeakMeter::new(RATE);
    let loud: Vec<f32> = (0..4_800).map(|i| sine(i, RATE, 220.0, 0.4)).collect();
    other.push_mono(&loud, RATE, 10);
    assert!(other.peaks(11)[2] > 0.3);
    other.push_mono(&[0.2; 5], 44_100, 20);
    assert_eq!(other.rate(), 44_100);
    assert_eq!(other.peaks(21), [0.0; 5]);
}

#[test]
fn notices_are_bounded_coalesce_levels_and_keep_status_pending() {
    let (tx, rx) = mpsc::sync_channel::<HudStatus>(1);
    let mut notices = NoticeSender::new(tx);
    let frame = HudLevelFrame {
        session_id: 1,
        generation: 2,
        channel: HudMeterChannel::Microphone,
        peaks: [0.1; 5],
        host_ns: 3,
    };
    notices.push_level(frame);
    notices.push_level(frame);
    assert_eq!(notices.levels_dropped(), 1);
    let status = HudStatus::Input {
        session_id: 1,
        generation: 2,
        channel: HudInputChannel::Microphone,
        on: false,
        reason: Some(ERR_MIC_LOST.clone()),
    };
    notices.push_status(status.clone());
    assert!(matches!(rx.recv().unwrap(), HudStatus::Levels(_)));
    // The status was not lost to the full level channel: it is queued and
    // delivers as soon as the controller drains.
    notices.flush_pending();
    assert_eq!(rx.recv().unwrap(), status);
    for _ in 0..30 {
        notices.push_status(status.clone());
    }
    assert!(notices.statuses_dropped() > 0);
    let mut delivered = 0;
    loop {
        notices.flush_pending();
        if rx.try_recv().is_ok() {
            delivered += 1;
        } else {
            break;
        }
    }
    assert_eq!(delivered, 17);
}

#[test]
fn mic_source_resolution_matches_existing_dictation_rules() {
    assert_eq!(MicSource::resolve("none", Some("Mic")), MicSource::None);
    assert_eq!(MicSource::resolve(" NONE ", Some("Mic")), MicSource::None);
    assert_eq!(
        MicSource::resolve("default", Some("Mic")),
        MicSource::Dictation
    );
    assert_eq!(MicSource::resolve("", None), MicSource::Dictation);
    assert_eq!(MicSource::resolve("Mic", Some("Mic")), MicSource::Dictation);
    assert_eq!(
        MicSource::resolve("USB Mic", Some("Mic")),
        MicSource::Device("USB Mic".into())
    );
    assert_eq!(
        MicSource::resolve("USB Mic", None),
        MicSource::Device("USB Mic".into())
    );
}

#[test]
fn live_mic_resolution_defaults_initial_off_none_and_keeps_named_missing() {
    // Initially off with no saved device uses the default selected/available
    // input on explicit toggle-on.
    assert_eq!(
        MicSource::resolve_live("none", Some("Mic"), false),
        MicSource::Dictation
    );
    assert_eq!(
        MicSource::resolve_live("none", None, false),
        MicSource::Dictation
    );
    assert_eq!(
        MicSource::resolve_live("default", Some("USB Mic"), false),
        MicSource::Dictation
    );
    assert_eq!(
        MicSource::resolve_live("default", None, false),
        MicSource::Dictation
    );
    // A named device stays exact, present or missing, and never becomes the
    // default or dictation device.
    assert_eq!(
        MicSource::resolve_live("Missing Mic", None, false),
        MicSource::Device("Missing Mic".into())
    );
    assert_eq!(
        MicSource::resolve_live("USB Mic", Some("Mic"), true),
        MicSource::Device("USB Mic".into())
    );
    // Initially on with no device is rejected by LiveAudio::start.
    assert_eq!(MicSource::resolve_live("none", None, true), MicSource::None);
}

#[test]
fn live_session_toggles_writes_padded_tracks_sidecar_and_separate_levels() {
    let dir = temp_dir("session");
    let anchor = CaptureInstant::from_nanos(ANCHOR_NS);
    let flags = Arc::new(LiveFlags::default());
    let (tx, rx) = mpsc::sync_channel::<HudStatus>(64);
    let mut session = LiveSession::new(
        7,
        3,
        dir.clone(),
        anchor,
        MicSource::Device("Test Mic".into()),
        Arc::clone(&flags),
        NoticeSender::new(tx),
    );
    assert!(!session.mic_enabled() && !session.system_enabled());
    assert!(!flags.get(HudMeterChannel::Microphone));
    assert!(!dir.join(MIC_FILE_NAME).exists());
    assert!(!dir.join(SYSTEM_FILE_NAME).exists());

    // Both inputs start off; enable mic at 1.0 s and system at 2.0 s.
    session
        .begin_microphone(at(ANCHOR_NS, 48_000, RATE))
        .unwrap();
    assert!(flags.get(HudMeterChannel::Microphone));
    for chunk in 0..20 {
        let start = 48_000 + 4_176 + chunk * 480;
        let samples: Vec<f32> = (start..start + 480)
            .map(|i| 0.10 + sine(i, RATE, 220.0, 0.20))
            .collect();
        session
            .push_microphone(&samples, RATE, at(ANCHOR_NS, start + 480, RATE))
            .unwrap();
    }
    session.begin_microphone_close(at(ANCHOR_NS, 144_000, RATE));
    let crossing: Vec<f32> = (140_000..144_500)
        .map(|i| sine(i, RATE, 220.0, 0.20))
        .collect();
    session
        .push_microphone(&crossing, RATE, at(ANCHOR_NS, 144_500, RATE))
        .unwrap();
    session
        .end_microphone(at(ANCHOR_NS, 144_000, RATE))
        .unwrap();
    assert!(!flags.get(HudMeterChannel::Microphone));

    session.begin_system(at(ANCHOR_NS, 96_000, RATE)).unwrap();
    assert!(flags.get(HudMeterChannel::SystemAudio));
    for chunk in 0..20 {
        let start = 98_400 + chunk * 480;
        let mut stereo = Vec::with_capacity(960);
        for i in start..start + 480 {
            let value = sine(i, RATE, 660.0, 0.50);
            stereo.push(value);
            stereo.push(value);
        }
        session
            .push_system(&stereo, RATE, at(ANCHOR_NS, start + 480, RATE))
            .unwrap();
    }
    session.begin_system_close(at(ANCHOR_NS, 168_000, RATE));
    session.end_system(at(ANCHOR_NS, 168_000, RATE)).unwrap();
    assert!(!flags.get(HudMeterChannel::SystemAudio));

    // Levels: disabled channels emit nothing.
    let tick = at(ANCHOR_NS, 130_000, RATE);
    session.emit_levels(tick);
    session.finish(at(ANCHOR_NS, 192_000, RATE)).unwrap();
    let sidecar_path = dir.join("hud_audio.json");
    let sidecar = read_sidecar(&dir);
    assert_eq!(sidecar["version"].as_u64(), Some(1));
    assert_eq!(sidecar["anchor_ns"].as_u64(), Some(ANCHOR_NS));
    let files = sidecar["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert!(files.iter().any(|file| file["kind"].as_str() == Some("mic")
        && file["name"].as_str() == Some("mic.wav")
        && file["channels"].as_u64() == Some(1)
        && file["sample_rate"].as_u64() == Some(u64::from(RATE))));
    assert!(
        files
            .iter()
            .any(|file| file["kind"].as_str() == Some("system")
                && file["name"].as_str() == Some("system.wav")
                && file["channels"].as_u64() == Some(2)
                && file["sample_rate"].as_u64() == Some(u64::from(RATE)))
    );
    assert_eq!(files[0]["anchor_ns"].as_u64(), Some(ANCHOR_NS));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&sidecar_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    let (mic_spec, mic_samples) = read_wav(&dir.join(MIC_FILE_NAME));
    assert_eq!(mic_spec.sample_rate, RATE);
    assert_eq!(mic_samples.len(), 192_000);
    let (sys_spec, sys_samples) = read_wav(&dir.join(SYSTEM_FILE_NAME));
    assert_eq!(sys_spec.sample_rate, RATE);
    assert_eq!(sys_spec.channels, 2);
    assert_eq!(sys_samples.len(), 192_000 * 2);

    // Levels captured during the take: disabled channels emit no frames.
    let mut mic_frames = 0;
    let mut system_frames = 0;
    let mut other_notices = 0;
    while let Ok(status) = rx.try_recv() {
        if let HudStatus::Levels(frame) = status {
            match frame.channel {
                HudMeterChannel::Microphone => mic_frames += 1,
                HudMeterChannel::SystemAudio => system_frames += 1,
            }
            assert_eq!(frame.session_id, 7);
            assert_eq!(frame.generation, 3);
        } else {
            other_notices += 1;
        }
    }
    assert_eq!(mic_frames, 0);
    assert_eq!(system_frames, 0);
    assert_eq!(other_notices, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn live_session_levels_are_real_independent_and_failures_turn_off_with_status() {
    let dir = temp_dir("session-fail");
    let anchor = CaptureInstant::from_nanos(ANCHOR_NS);
    let flags = Arc::new(LiveFlags::default());
    let (tx, rx) = mpsc::sync_channel::<HudStatus>(64);
    let mut session = LiveSession::new(
        9,
        4,
        dir.clone(),
        anchor,
        MicSource::Device("Test Mic".into()),
        Arc::clone(&flags),
        NoticeSender::new(tx),
    );
    session.begin_microphone(anchor).unwrap();
    session.begin_system(anchor).unwrap();
    let mut stereo = Vec::new();
    for i in 0..6_720 {
        stereo.push(sine(i, RATE, 660.0, 0.50));
        stereo.push(sine(i, RATE, 660.0, 0.50));
    }
    session
        .push_system(&stereo, RATE, at(ANCHOR_NS, 6_720, RATE))
        .unwrap();
    let mic_samples: Vec<f32> = (0..6_720)
        .map(|i| 0.10 + sine(i, RATE, 220.0, 0.20))
        .collect();
    session
        .push_microphone(&mic_samples, RATE, at(ANCHOR_NS, 6_720, RATE))
        .unwrap();
    let tick = at(ANCHOR_NS, 6_720, RATE);
    session.emit_levels(tick);
    // Both enabled channels emitted one real frame with independent levels.
    let mut levels = Vec::new();
    while let Ok(status) = rx.try_recv() {
        if let HudStatus::Levels(frame) = status {
            levels.push(frame);
        }
    }
    assert_eq!(levels.len(), 2);
    let mic = levels
        .iter()
        .find(|frame| frame.channel == HudMeterChannel::Microphone)
        .unwrap();
    let system = levels
        .iter()
        .find(|frame| frame.channel == HudMeterChannel::SystemAudio)
        .unwrap();
    assert!((mic.peaks[2] - 0.20).abs() < 0.04, "{:?}", mic.peaks);
    assert!((system.peaks[2] - 0.50).abs() < 0.06, "{:?}", system.peaks);
    assert_eq!(mic.host_ns, tick.as_nanos());
    assert_eq!(system.host_ns, tick.as_nanos());

    // Mid-take microphone failure: off + status, system keeps recording.
    let failed = session.fail_microphone(at(ANCHOR_NS, 9_600, RATE), ERR_MIC_LOST.clone());
    assert!(failed);
    assert!(!session.mic_enabled());
    assert!(session.system_enabled());
    assert!(!flags.get(HudMeterChannel::Microphone));
    assert!(flags.get(HudMeterChannel::SystemAudio));
    let mut notices = Vec::new();
    while let Ok(status) = rx.try_recv() {
        notices.push(status);
    }
    assert!(notices.iter().any(|status| matches!(
        status,
        HudStatus::Input {
            channel: HudInputChannel::Microphone,
            on: false,
            reason: Some(error),
            ..
        } if error.code == "audio_mic_disconnected"
    )));
    // Chunks pushed after failure are ignored; the system track still ends.
    session
        .push_microphone(&mic_samples, RATE, at(ANCHOR_NS, 12_000, RATE))
        .unwrap();
    session.finish(at(ANCHOR_NS, 48_000, RATE)).unwrap();
    let sidecar = read_sidecar(&dir);
    assert_eq!(sidecar["files"].as_array().unwrap().len(), 2);
    let (_, mic_wav) = read_wav(&dir.join(MIC_FILE_NAME));
    assert_eq!(mic_wav.len(), 48_000);
    // Real samples only in the first 200 ms; everything after failure is zero.
    assert!(mic_wav[..6_720].iter().any(|&sample| sample != 0));
    assert!(mic_wav[6_720..].iter().all(|&sample| sample == 0));
    let (_, sys_wav) = read_wav(&dir.join(SYSTEM_FILE_NAME));
    assert_eq!(sys_wav.len(), 48_000 * 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn failed_initial_mic_source_does_not_open_and_no_mic_is_an_error() {
    let dir = temp_dir("no-mic");
    let anchor = CaptureInstant::from_nanos(ANCHOR_NS);
    let flags = Arc::new(LiveFlags::default());
    let (tx, _rx) = mpsc::sync_channel::<HudStatus>(4);
    let mut session = LiveSession::new(
        1,
        1,
        dir.clone(),
        anchor,
        MicSource::None,
        flags,
        NoticeSender::new(tx),
    );
    let error = session.begin_microphone(anchor).unwrap_err();
    assert_eq!(error.code, "audio_no_microphone");
    assert!(!session.mic_enabled());
    assert!(!dir.join(MIC_FILE_NAME).exists());
    session.finish(at(ANCHOR_NS, 48_000, RATE)).unwrap();
    assert!(!dir.join(MIC_FILE_NAME).exists());
    assert!(!dir.join("hud_audio.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn initially_off_none_mic_resolves_to_the_default_source_for_toggle_on() {
    let dir = temp_dir("default-mic");
    let anchor = CaptureInstant::from_nanos(ANCHOR_NS);
    let flags = Arc::new(LiveFlags::default());
    let (tx, _rx) = mpsc::sync_channel::<HudStatus>(4);
    let source = MicSource::resolve_live("none", None, false);
    assert_eq!(source, MicSource::Dictation);
    let mut session = LiveSession::new(
        2,
        1,
        dir.clone(),
        anchor,
        source,
        flags,
        NoticeSender::new(tx),
    );
    session.begin_microphone(anchor).unwrap();
    assert!(session.mic_enabled());
    session.end_microphone(at(ANCHOR_NS, 48_000, RATE)).unwrap();
    session.finish(at(ANCHOR_NS, 48_000, RATE)).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

struct RecordingTimeline {
    closes: Mutex<Vec<CaptureInstant>>,
}

impl AudioTimeline for RecordingTimeline {
    fn open_sink(
        &self,
        _sink: mpsc::SyncSender<CaptureAudio>,
        _since: CaptureInstant,
    ) -> color_eyre::Result<()> {
        Ok(())
    }

    fn close_sink(&self, through: CaptureInstant) -> color_eyre::Result<Option<CaptureSinkClosed>> {
        self.closes.lock().unwrap().push(through);
        Ok(None)
    }
}

#[test]
fn live_audio_begin_stop_releases_dictation_sink_at_the_exact_instant() {
    let dir = temp_dir("live-begin-stop");
    let anchor = CaptureInstant::from_nanos(ANCHOR_NS);
    let timeline = RecordingTimeline {
        closes: Mutex::new(Vec::new()),
    };
    let (notices, _rx) = mpsc::sync_channel::<HudStatus>(8);
    let audio = LiveAudio::start(
        LiveAudioConfig {
            session_id: 1,
            generation: 1,
            bundle: dir.clone(),
            anchor,
            microphone: "none".to_owned(),
            microphone_on: false,
            system_audio_on: false,
            notices,
        },
        &timeline,
    )
    .unwrap();
    let stop_at = at(ANCHOR_NS, 24_000, RATE);
    let stopped = audio.begin_stop(stop_at, &timeline);
    assert_eq!(*timeline.closes.lock().unwrap(), vec![stop_at]);
    stopped.finish().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sync_stop_bounds_mic_and_system_to_the_exact_stop_before_disconnect_drain() {
    let dir = temp_dir("sync-close");
    let anchor = CaptureInstant::from_nanos(ANCHOR_NS);
    let flags = Arc::new(LiveFlags::default());
    let (tx, _rx) = mpsc::sync_channel::<HudStatus>(8);
    let mut session = LiveSession::new(
        11,
        2,
        dir.clone(),
        anchor,
        MicSource::Dictation,
        Arc::clone(&flags),
        NoticeSender::new(tx),
    );
    session.begin_microphone(anchor).unwrap();
    let early: Vec<f32> = (0..12_000).map(|i| sine(i, RATE, 220.0, 0.2)).collect();
    session
        .push_microphone(&early, RATE, at(ANCHOR_NS, 12_000, RATE))
        .unwrap();
    session.begin_system(anchor).unwrap();
    let early_system: Vec<f32> = (0..12_000)
        .flat_map(|i| {
            let value = sine(i, RATE, 330.0, 0.2);
            [value, value]
        })
        .collect();
    session
        .push_system(&early_system, RATE, at(ANCHOR_NS, 12_000, RATE))
        .unwrap();
    let stop = at(ANCHOR_NS, 24_000, RATE);
    flags.stop_at(stop);
    let _ = session.sync_stop();
    assert!(session.mic_closing());
    assert!(session.system_closing());
    let crossing: Vec<f32> = (20_000..28_000)
        .map(|i| sine(i, RATE, 220.0, 0.2))
        .collect();
    session
        .push_microphone(&crossing, RATE, at(ANCHOR_NS, 28_000, RATE))
        .unwrap();
    let crossing_system: Vec<f32> = (20_000..28_000)
        .flat_map(|i| {
            let value = sine(i, RATE, 330.0, 0.2);
            [value, value]
        })
        .collect();
    session
        .push_system(&crossing_system, RATE, at(ANCHOR_NS, 28_000, RATE))
        .unwrap();
    session.finish(stop).unwrap();
    let (_, wav) = read_wav(&dir.join(MIC_FILE_NAME));
    assert_eq!(wav.len(), 24_000, "mic is bounded to the exact stop frame");
    assert!(wav[..12_000].iter().any(|&sample| sample != 0));
    assert!(wav[12_000..20_000].iter().all(|&sample| sample == 0));
    assert!(wav[20_000..24_000].iter().any(|&sample| sample != 0));
    let (_, system) = read_wav(&dir.join(SYSTEM_FILE_NAME));
    assert_eq!(
        system.len(),
        24_000 * 2,
        "system audio is bounded to the exact stop frame"
    );
    assert!(system[..20_000 * 2].iter().any(|&sample| sample != 0));
    let _ = std::fs::remove_dir_all(&dir);
}
