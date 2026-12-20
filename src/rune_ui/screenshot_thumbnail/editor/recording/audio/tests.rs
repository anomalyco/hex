//! Offline audio tests: generated WAV fixtures only, no live audio device and no helper process.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rune::{AudioOutputState, SampleFormat};

use super::export::TempFile;
use super::mix::{
    RenderShared, SYNC_TOLERANCE_FRAMES, StreamTrack, audible_ready, duration_frames, frame_at_us,
    headroom, movie_frame_at, render_into, should_reanchor, speed_to_q32,
};
use super::output::{Preview, mixed_player_gain, output_health, preview_mutes_player};
use super::peaks::scan_peaks;
use super::stream::decode_chunk;
use super::track::{TrackAudio, TrackShared};
use super::wav::WavCursor;
use super::window::{CHUNK_FRAMES, Chunk, MAX_CHUNKS, Window, lock};
use super::{DUAL_TRACK_GAIN, Level, Levels, PEAK_BUCKETS, RecordingAudio, Source, TrackSpec};

static FIXTURE_NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let nonce = FIXTURE_NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "hex-recording-audio-test-{}-{name}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn write_wav(path: &Path, sample_rate: u32, channels: u16, samples: &[i16]) {
    let spec = hound::WavSpec {
        channels,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for &sample in samples {
        writer.write_sample(sample).unwrap();
    }
    writer.finalize().unwrap();
}

fn wait_for<T>(mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(value) = probe() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for background audio work"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for audio state"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn assert_close(actual: f32, expected: f32, tolerance: f32) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "expected {expected}, got {actual}"
    );
}

fn synthetic_chunk(start: i64, left: f32, right: f32) -> Chunk {
    let mut pcm = vec![0.0_f32; CHUNK_FRAMES * 2].into_boxed_slice();
    for frame in 0..CHUNK_FRAMES {
        pcm[frame * 2] = left;
        pcm[frame * 2 + 1] = right;
    }
    Chunk::new(start, pcm)
}

fn ramp_chunk(start: i64) -> Chunk {
    let mut pcm = vec![0.0_f32; CHUNK_FRAMES * 2].into_boxed_slice();
    for frame in 0..CHUNK_FRAMES {
        let value = (start + frame as i64) as f32 / CHUNK_FRAMES as f32;
        pcm[frame * 2] = value;
        pcm[frame * 2 + 1] = value;
    }
    Chunk::new(start, pcm)
}

fn insert_chunk(shared: &Arc<TrackShared>, chunk: Chunk) {
    lock(&shared.window).insert(chunk);
    shared.ready.store(true, Ordering::Release);
}

fn ramp_render(duration_us: u64) -> (Arc<TrackShared>, RenderShared) {
    let track = Arc::new(TrackShared::new(Source::Microphone, 0, duration_us));
    insert_chunk(&track, ramp_chunk(0));
    let render = RenderShared::new(
        duration_us,
        duration_frames(duration_us),
        Levels::default(),
        vec![StreamTrack {
            shared: track.clone(),
            source: Source::Microphone,
            gain_scale: headroom(1),
        }],
    );
    (track, render)
}

#[test]
fn peaks_apply_signed_offsets_and_normalize_absolute_amplitude() {
    let fixture = Fixture::new("peaks");
    let path = fixture.path("track.wav");
    let mut samples = vec![0_i16; 1600];
    samples[0] = 32767;
    samples[800] = 16384;
    write_wav(&path, 16_000, 1, &samples);
    let stop = AtomicBool::new(false);

    let centered = scan_peaks(&path, 0, 100_000, &stop).unwrap();
    assert_eq!(centered.len(), PEAK_BUCKETS);
    assert_close(centered[0], 32767.0 / 32768.0, 0.001);
    assert_close(centered[1024], 0.5, 0.001);
    assert_eq!(centered[2047], 0.0);

    let delayed = scan_peaks(&path, 50, 100_000, &stop).unwrap();
    assert_eq!(delayed[0], 0.0);
    assert_close(delayed[1024], 32767.0 / 32768.0, 0.001);

    let advanced = scan_peaks(&path, -50, 100_000, &stop).unwrap();
    assert_close(advanced[0], 0.5, 0.001);
    assert_eq!(advanced[1024], 0.0);
    assert!(advanced.iter().skip(1).all(|peak| *peak == 0.0));

    let stereo_path = fixture.path("stereo.wav");
    let mut stereo = vec![0_i16; 3200];
    stereo[0] = 1000;
    stereo[1] = -16384;
    stereo[1600] = 32767;
    stereo[1601] = 0;
    write_wav(&stereo_path, 16_000, 2, &stereo);
    let stereo_peaks = scan_peaks(&stereo_path, 0, 100_000, &stop).unwrap();
    assert_close(stereo_peaks[0], 0.5, 0.001);
    assert_close(stereo_peaks[1024], 1.0, 0.001);

    assert!(scan_peaks(&path, 0, 0, &stop).unwrap().is_empty());

    let stopped = AtomicBool::new(true);
    assert!(scan_peaks(&path, 0, 100_000, &stopped).is_err());
}

#[test]
fn decode_chunk_resamples_fractional_rates_and_honors_offsets_and_stereo() {
    let fixture = Fixture::new("chunks");

    // 16 kHz mono two-sample ramp: 48 kHz linear interpolation at frames 0..3 is 0, 1/3, 2/3, 1.
    let ramp = fixture.path("ramp.wav");
    write_wav(&ramp, 16_000, 1, &[0, 32767]);
    let mut cursor = WavCursor::open(&ramp).unwrap();
    let info = cursor.info();
    assert_eq!(
        (info.sample_rate, info.channels, info.frames),
        (16_000, 1, 2)
    );
    let chunk = decode_chunk(&mut cursor, info, 0, 0).unwrap();
    assert_eq!(chunk.start, 0);
    assert_eq!(chunk.pcm.len(), CHUNK_FRAMES * 2);
    assert_close(chunk.pcm[0], 0.0, 0.001);
    assert_close(chunk.pcm[2], 1.0 / 3.0, 0.01);
    assert_close(chunk.pcm[4], 2.0 / 3.0, 0.01);
    assert_close(chunk.pcm[6], 1.0, 0.001);

    // Non-integer source ratio (44.1 kHz -> 48 kHz) interpolates fractional source positions.
    let cd = fixture.path("cd.wav");
    write_wav(&cd, 44_100, 1, &[0, 16384, -16384, 0]);
    let mut cursor = WavCursor::open(&cd).unwrap();
    let info = cursor.info();
    let cd_chunk = decode_chunk(&mut cursor, info, 0, 0).unwrap();
    assert_close(cd_chunk.pcm[0], 0.0, 0.001);
    assert_close(cd_chunk.pcm[2], 0.5 * 0.91875, 0.01);
    assert_close(cd_chunk.pcm[4], 0.5 + (-1.0) * 0.8375, 0.01);
    assert_close(cd_chunk.pcm[6], -0.5 * (1.0 - 0.75625), 0.01);

    // Signed offset: source sample 16 lands at movie frame 0 with -1 ms, and source sample 0
    // lands at movie frame 48 with +1 ms.
    let offset_path = fixture.path("offset.wav");
    let mut samples = vec![0_i16; 160];
    samples[16] = 16384;
    write_wav(&offset_path, 16_000, 1, &samples);
    let mut cursor = WavCursor::open(&offset_path).unwrap();
    let info = cursor.info();
    let negative = decode_chunk(&mut cursor, info, 0, -1).unwrap();
    assert_close(negative.pcm[0], 0.5, 0.001);

    let mut samples = vec![0_i16; 160];
    samples[0] = 16384;
    write_wav(&offset_path, 16_000, 1, &samples);
    let mut cursor = WavCursor::open(&offset_path).unwrap();
    let info = cursor.info();
    let positive = decode_chunk(&mut cursor, info, 0, 1).unwrap();
    assert_eq!(positive.pcm[0], 0.0);
    assert_close(positive.pcm[48 * 2], 0.5, 0.001);

    // Stereo source maps channels directly.
    let stereo = fixture.path("stereo.wav");
    write_wav(&stereo, 48_000, 2, &[16384, -16384, 16384, -16384]);
    let mut cursor = WavCursor::open(&stereo).unwrap();
    let info = cursor.info();
    let stereo_chunk = decode_chunk(&mut cursor, info, 0, 0).unwrap();
    assert_close(stereo_chunk.pcm[0], 0.5, 0.001);
    assert_close(stereo_chunk.pcm[1], -0.5, 0.001);
}

#[test]
fn window_lookup_retention_fractional_sampling_and_temp_cleanup() {
    let mut window = Window::new();
    window.insert(synthetic_chunk(0, 0.25, 0.5));
    window.insert(synthetic_chunk(CHUNK_FRAMES as i64, 0.75, 1.0));
    assert_eq!(window.sample(0), Some([0.25, 0.5]));
    assert_eq!(window.sample(CHUNK_FRAMES as i64), Some([0.75, 1.0]));
    assert_eq!(window.sample(-1), None);
    assert_eq!(window.sample(CHUNK_FRAMES as i64 + 1), Some([0.75, 1.0]));
    assert!(window.has(0));

    let ramp = ramp_chunk(0);
    let mut fractional = Window::new();
    fractional.insert(ramp);
    let position = (100_i128 << 32) + (1_i128 << 30);
    let sample = fractional.sample_q32(position).unwrap();
    assert_close(sample[0], 100.25 / CHUNK_FRAMES as f32, 0.0001);

    window.retain_range(CHUNK_FRAMES as i64, CHUNK_FRAMES as i64 + 1);
    assert_eq!(window.chunks.len(), 1);
    assert!(!window.has(0));
    assert!(MAX_CHUNKS >= 2);

    let temp = TempFile::create().unwrap();
    let dir = temp.file().parent().unwrap().to_path_buf();
    fs::write(temp.file(), b"wav").unwrap();
    let temp = Arc::new(temp);
    let clone = temp.clone();
    assert!(dir.is_dir());
    drop(temp);
    assert!(dir.is_dir(), "clone still owns the temporary WAV");
    drop(clone);
    assert!(!dir.exists(), "last owner removes the temporary WAV");
}

#[test]
fn render_mixes_one_shared_clock_with_dual_and_single_gains_levels_and_clamp() {
    let mic = Arc::new(TrackShared::new(Source::Microphone, 0, 200_000));
    let system = Arc::new(TrackShared::new(Source::System, 0, 200_000));
    insert_chunk(&mic, synthetic_chunk(0, 0.5, 0.25));
    insert_chunk(&system, synthetic_chunk(0, 0.5, 0.25));
    assert_eq!(headroom(2), DUAL_TRACK_GAIN);
    assert_eq!(headroom(1), 1.0);

    let dual = RenderShared::new(
        200_000,
        duration_frames(200_000),
        Levels::default(),
        vec![
            StreamTrack {
                shared: mic.clone(),
                source: Source::Microphone,
                gain_scale: headroom(2),
            },
            StreamTrack {
                shared: system.clone(),
                source: Source::System,
                gain_scale: headroom(2),
            },
        ],
    );
    let mut out = [0.0_f32; 8];
    assert_eq!(render_into(&dual, &mut out, 0, 48_000, 2, false), 4);
    for frame in 0..4 {
        assert_close(out[frame * 2], 0.72, 0.0001);
        assert_close(out[frame * 2 + 1], 0.36, 0.0001);
    }
    assert_eq!(mic.focus.load(Ordering::Acquire), 4);
    assert_eq!(system.focus.load(Ordering::Acquire), 4);

    // Disabled source is silent; individual levels apply linearly under the shared 0.72 headroom.
    dual.levels.set(Source::Microphone, Level::new(false, 100));
    dual.levels.set(Source::System, Level::new(true, 50));
    let mut out = [0.0_f32; 8];
    render_into(&dual, &mut out, 0, 48_000, 2, false);
    assert_close(out[0], 0.5 * 0.5 * 0.72, 0.0001);
    assert_close(out[1], 0.25 * 0.5 * 0.72, 0.0001);

    dual.levels.set_levels(Levels {
        microphone: Level::new(true, 50),
        system: Level::new(true, 100),
        mixed: Level::UNITY,
    });
    let mut out = [0.0_f32; 8];
    render_into(&dual, &mut out, 0, 48_000, 2, false);
    assert_close(out[0], 0.5 * 0.5 * 0.72 + 0.5 * 0.72, 0.0001);
    assert_close(out[1], 0.25 * 0.5 * 0.72 + 0.25 * 0.72, 0.0001);

    // Single source has unity gain and no 0.72 headroom.
    let single = RenderShared::new(
        200_000,
        duration_frames(200_000),
        Levels::default(),
        vec![StreamTrack {
            shared: mic.clone(),
            source: Source::Microphone,
            gain_scale: headroom(1),
        }],
    );
    let mut out = [0.0_f32; 8];
    render_into(&single, &mut out, 0, 48_000, 2, false);
    assert_close(out[0], 0.5, 0.0001);
    assert_close(out[1], 0.25, 0.0001);

    // Dual full-scale sources clamp to [-1, 1].
    let loud_a = Arc::new(TrackShared::new(Source::Microphone, 0, 100_000));
    let loud_b = Arc::new(TrackShared::new(Source::System, 0, 100_000));
    insert_chunk(&loud_a, synthetic_chunk(0, 1.0, -1.0));
    insert_chunk(&loud_b, synthetic_chunk(0, 1.0, -1.0));
    let loud = RenderShared::new(
        100_000,
        duration_frames(100_000),
        Levels::default(),
        vec![
            StreamTrack {
                shared: loud_a,
                source: Source::Microphone,
                gain_scale: headroom(2),
            },
            StreamTrack {
                shared: loud_b,
                source: Source::System,
                gain_scale: headroom(2),
            },
        ],
    );
    let mut out = [0.0_f32; 8];
    render_into(&loud, &mut out, 0, 48_000, 2, false);
    assert_close(out[0], 1.0, 0.0001);
    assert_close(out[1], -1.0, 0.0001);

    // A mismatched device format produces silence with the same frame count.
    let mut out = [1.0_f32; 8];
    assert_eq!(render_into(&loud, &mut out, 0, 44_100, 2, false), 4);
    assert!(out.iter().all(|sample| *sample == 0.0));
}

#[test]
fn audible_tracks_only_gate_availability_render_and_keep_dual_headroom() {
    let muted = Arc::new(TrackShared::new(Source::Microphone, 0, 100_000));
    muted.failed.store(true, Ordering::Release);
    let system = Arc::new(TrackShared::new(Source::System, 0, 100_000));
    insert_chunk(&system, synthetic_chunk(0, 0.5, 0.25));
    let render = RenderShared::new(
        100_000,
        duration_frames(100_000),
        Levels {
            microphone: Level::new(false, 100),
            system: Level::UNITY,
            mixed: Level::UNITY,
        },
        vec![
            StreamTrack {
                shared: muted.clone(),
                source: Source::Microphone,
                gain_scale: headroom(2),
            },
            StreamTrack {
                shared: system.clone(),
                source: Source::System,
                gain_scale: headroom(2),
            },
        ],
    );
    assert!(audible_ready(&render));
    let mut out = [0.0_f32; 8];
    render_into(&render, &mut out, 0, 48_000, 2, false);
    assert_close(out[0], 0.5 * 0.72, 0.0001);
    assert_close(out[1], 0.25 * 0.72, 0.0001);

    // Making the unavailable/failed track audible gates playback immediately.
    render.levels.set(Source::Microphone, Level::new(true, 50));
    assert!(!audible_ready(&render));
    let mut out = [1.0_f32; 8];
    render_into(&render, &mut out, 0, 48_000, 2, false);
    assert!(out.iter().all(|sample| *sample == 0.0));

    // All muted tracks have nothing audible to wait for: availability is not gated by them and
    // the render callback stays silent.
    render
        .levels
        .set(Source::Microphone, Level::new(false, 100));
    render.levels.set(Source::System, Level::new(false, 100));
    assert!(audible_ready(&render));
    let mut out = [1.0_f32; 8];
    render_into(&render, &mut out, 0, 48_000, 2, false);
    assert!(out.iter().all(|sample| *sample == 0.0));

    // An audible loading source also keeps the callback silent until ready.
    let pending = Arc::new(TrackShared::new(Source::Microphone, 0, 100_000));
    lock(&pending.window).insert(synthetic_chunk(0, 0.5, 0.5));
    let pending_render = RenderShared::new(
        100_000,
        duration_frames(100_000),
        Levels::default(),
        vec![StreamTrack {
            shared: pending.clone(),
            source: Source::Microphone,
            gain_scale: headroom(1),
        }],
    );
    assert!(!audible_ready(&pending_render));
    let mut out = [1.0_f32; 8];
    render_into(&pending_render, &mut out, 0, 48_000, 2, false);
    assert!(out.iter().all(|sample| *sample == 0.0));
    pending.ready.store(true, Ordering::Release);
    assert!(audible_ready(&pending_render));
    render_into(&pending_render, &mut out, 0, 48_000, 2, false);
    assert_close(out[0], 0.5, 0.0001);
    pending.failed.store(true, Ordering::Release);
    assert!(!audible_ready(&pending_render));
    let mut out = [1.0_f32; 8];
    render_into(&pending_render, &mut out, 0, 48_000, 2, false);
    assert!(out.iter().all(|sample| *sample == 0.0));
}

#[test]
fn shared_clock_interpolates_fractional_speeds_and_reanchors_on_rollback_and_discontinuity() {
    let (_track, render) = ramp_render(10_000_000);
    assert_eq!(duration_frames(1_000_000), 48_000);
    assert_eq!(frame_at_us(500_000), 24_000);

    render.clock.store(0, 100, speed_to_q32(2.0));
    assert_eq!(movie_frame_at(0, 100, speed_to_q32(2.0), 0), 100);
    assert_eq!(movie_frame_at(0, 100, speed_to_q32(2.0), 3), 106);
    let mut out = [0.0_f32; 8];
    render_into(&render, &mut out, 0, 48_000, 2, false);
    for (index, frame) in [100.0_f32, 102.0, 104.0, 106.0].into_iter().enumerate() {
        assert_close(out[index * 2], frame / CHUNK_FRAMES as f32, 0.0001);
    }

    render.clock.store(0, 100, speed_to_q32(0.25));
    let mut out = [0.0_f32; 8];
    render_into(&render, &mut out, 0, 48_000, 2, false);
    for index in 0..4 {
        let expected = (100.0 + index as f32 * 0.25) / CHUNK_FRAMES as f32;
        assert_close(out[index * 2], expected, 0.0001);
    }

    render.clock.store(1_000, 200, speed_to_q32(1.5));
    let mut out = [0.0_f32; 8];
    render_into(&render, &mut out, 1_000, 48_000, 2, false);
    for (index, frame) in [200.0_f32, 201.5, 203.0, 204.5].into_iter().enumerate() {
        assert_close(out[index * 2], frame / CHUNK_FRAMES as f32, 0.0001);
    }
    let snapshot = render.clock.snapshot().unwrap();
    assert_eq!(snapshot.0, 1_000);
    assert_eq!(snapshot.1, 200);
    assert_eq!(snapshot.2, speed_to_q32(1.5));

    // A rollback (frame_index below the previous rendered end) re-anchors on the same line.
    let (_, rollback) = ramp_render(1_000_000);
    let q32 = speed_to_q32(1.0);
    rollback.clock.store(0, 100, q32);
    let mut out = [0.0_f32; 8];
    render_into(&rollback, &mut out, 0, 48_000, 2, false);
    assert_eq!(rollback.clock.snapshot(), Some((0, 100, q32)));
    render_into(&rollback, &mut out, 1, 48_000, 2, false);
    assert_eq!(rollback.clock.snapshot(), Some((1, 101, q32)));
    for (index, frame) in [101.0_f32, 102.0, 103.0, 104.0].into_iter().enumerate() {
        assert_close(out[index * 2], frame / CHUNK_FRAMES as f32, 0.0001);
    }

    // Discontinuity re-anchors even when frame_index advanced.
    render_into(&rollback, &mut out, 5, 48_000, 2, true);
    assert_eq!(rollback.clock.snapshot(), Some((5, 105, q32)));

    // Preview seek/sync/speed work without opening a device when no separate tracks stream.
    let empty = Arc::new(RenderShared::new(
        200_000,
        duration_frames(200_000),
        Levels::default(),
        Vec::new(),
    ));
    let preview = Preview::new(empty.clone(), false);
    preview.seek(100_000);
    let snapshot = empty.clock.snapshot().unwrap();
    assert_eq!(snapshot.0, 0);
    assert_eq!(snapshot.1, frame_at_us(100_000));
    preview.sync(0.05);
    assert_close(empty.clock.snapshot().unwrap().1 as f32, 2_400.0, 1.0);
    preview.set_speed(0.1);
    assert_close(preview.speed(), 0.25, 0.0001);
    preview.set_speed(9.0);
    assert_close(preview.speed(), 2.0, 0.0001);
    preview.set_speed(f32::NAN);
    assert_close(preview.speed(), 2.0, 0.0001);
    preview.sync(99.0);
    assert_eq!(empty.clock.snapshot().unwrap().1, empty.duration_frames);
    preview.sync(f64::NAN);
    preview.set_levels(Levels::default());
    preview.play();
    preview.pause();
    preview.close();
}

#[test]
fn drift_tolerance_is_25ms_and_output_health_detects_loss_and_format_mismatch() {
    assert_eq!(SYNC_TOLERANCE_FRAMES, 1_200);
    assert!(!should_reanchor(1_000, 2_200));
    assert!(should_reanchor(1_000, 2_201));
    assert!(should_reanchor(5_000, 3_799));
    assert!(!should_reanchor(5_000, 3_800));

    assert!(output_health(AudioOutputState::Paused, 48_000, 2, SampleFormat::F32).is_ok());
    assert!(output_health(AudioOutputState::Playing, 48_000, 2, SampleFormat::F32).is_ok());
    assert!(output_health(AudioOutputState::Ended, 48_000, 2, SampleFormat::F32).is_err());
    assert!(output_health(AudioOutputState::Draining, 48_000, 2, SampleFormat::F32).is_err());
    let lost = output_health(
        AudioOutputState::DeviceLost("unplugged".into()),
        48_000,
        2,
        SampleFormat::F32,
    )
    .unwrap_err();
    assert!(lost.contains("device lost") && lost.contains("unplugged"));
    let rate = output_health(AudioOutputState::Paused, 44_100, 2, SampleFormat::F32).unwrap_err();
    assert!(rate.contains("format"));
    assert!(output_health(AudioOutputState::Paused, 48_000, 1, SampleFormat::F32).is_err());
    assert!(output_health(AudioOutputState::Paused, 48_000, 2, SampleFormat::I16).is_err());
}

#[test]
fn mixed_only_uses_player_gain_policy_clamps_and_owns_guard() {
    let fixture = Fixture::new("mixed");
    let path = fixture.path("mixed.wav");
    let samples = vec![8192_i16; 1600];
    write_wav(&path, 16_000, 1, &samples);

    let guard: super::Lease = Arc::new(());
    let weak = Arc::downgrade(&guard);
    let audio = RecordingAudio::new(
        vec![TrackSpec::new(Source::Mixed, path.clone(), 0)],
        100_000,
        Some(guard),
    );
    assert!(audio.is_mixed_only());
    assert!(!audio.preview_available());
    assert!(weak.upgrade().is_some(), "audio owns the lease guard");

    let peaks = wait_for(|| audio.track(Source::Mixed).and_then(|track| track.peaks()));
    assert_eq!(peaks.len(), PEAK_BUCKETS);
    assert_close(peaks[0], 0.25, 0.001);
    let track = audio.track(Source::Mixed).unwrap();
    assert!(track.error().is_none());
    assert!(track.playback_error().is_none());
    assert!(track.peaks_error().is_none());
    assert!(audio.error().is_none());

    audio.set_levels(Levels {
        microphone: Level::UNITY,
        system: Level::UNITY,
        mixed: Level::new(true, 50),
    });
    assert_close(mixed_player_gain(Level::new(true, 50)), 0.5, 0.0001);
    assert_close(mixed_player_gain(Level::new(false, 50)), 0.0, 0.0001);
    assert_eq!(Level::new(true, 200).percent, 100);
    assert_close(Level::new(true, 200).gain(), 1.0, 0.0001);

    assert!(!preview_mutes_player(true, true));
    assert!(preview_mutes_player(false, true));
    assert!(!preview_mutes_player(false, false));

    audio.set_speed(0.1);
    assert_close(audio.speed(), 0.25, 0.0001);
    audio.set_speed(9.0);
    assert_close(audio.speed(), 2.0, 0.0001);
    audio.set_speed(1.0);
    audio.play();
    audio.seek(50_000);
    audio.sync(0.02);
    audio.sync(f64::NAN);
    audio.seek(u64::MAX);
    audio.pause();
    assert!(audio.track(Source::Microphone).is_none());

    drop(audio);
    wait_until(|| weak.upgrade().is_none());
}

#[test]
fn background_track_streams_peaks_and_refills_on_condvar_notification_without_polling() {
    let fixture = Fixture::new("background");
    let path = fixture.path("mic.wav");
    let samples = vec![16384_i16; 1600];
    write_wav(&path, 16_000, 1, &samples);

    let track = TrackAudio::load(Source::Microphone, path.clone(), 0, 100_000, None);
    let peaks = wait_for(|| track.peaks());
    assert_eq!(peaks.len(), PEAK_BUCKETS);
    assert_close(peaks[0], 0.5, 0.001);
    let shared = track.shared();
    wait_until(|| shared.ready.load(Ordering::Acquire));
    assert!(track.error().is_none());
    assert_eq!(track.source(), Source::Microphone);
    assert_eq!(shared.offset_ms, 0);
    assert_eq!(shared.duration_us, 100_000);

    let first = wait_for(|| {
        let window = lock(&shared.window);
        window.sample(0)
    });
    assert_close(first[0], 0.5, 0.01);
    assert!(lock(&shared.window).chunks.len() <= MAX_CHUNKS);
    drop(track);

    // A long movie clock over a short source fills a bounded window, sleeps on the condvar, then
    // wakes on a focus change notification to refill around the new playhead.
    let refill_path = fixture.path("refill.wav");
    write_wav(&refill_path, 16_000, 1, &samples);
    let track = TrackAudio::load(Source::Microphone, refill_path, 0, 10_000_000, None);
    let shared = track.shared();
    wait_for(|| {
        let window = lock(&shared.window);
        (window.chunks.len() == MAX_CHUNKS).then_some(())
    });
    shared.set_focus(432_000);
    shared.notify();
    wait_for(|| {
        let window = lock(&shared.window);
        window.has(210 * CHUNK_FRAMES as i64).then_some(())
    });
    let window = lock(&shared.window);
    assert!(window.chunks.len() <= MAX_CHUNKS);
    assert!(!window.has(0));
    assert!(window.sample(432_000).is_some());
    drop(window);
    drop(track);
}

#[test]
fn invalid_wav_and_peak_failures_are_distinguished_offline() {
    let fixture = Fixture::new("invalid");
    let path = fixture.path("broken.wav");
    fs::write(&path, b"not a wav").unwrap();
    let track = TrackAudio::load(Source::System, path.clone(), 0, 100_000, None);
    let error = wait_for(|| track.error());
    assert!(error.contains("could not open audio"));
    assert!(track.playback_error().is_some());
    assert!(track.peaks_error().is_none());
    assert!(track.shared().failed.load(Ordering::Acquire));
    assert!(track.peaks().is_none());

    let shared = TrackShared::new(Source::Microphone, 0, 100_000);
    shared.fail_peaks("peaks failed".into());
    assert_eq!(shared.peaks_error().as_deref(), Some("peaks failed"));
    assert!(shared.playback_error().is_none());
    assert!(!shared.failed.load(Ordering::Acquire));
    shared.fail_playback("playback failed".into());
    assert_eq!(shared.playback_error().as_deref(), Some("playback failed"));
    assert!(shared.failed.load(Ordering::Acquire));
}
