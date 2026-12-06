//! Direct `16,000 Hz` mono `f32` DoAP Opus decoder (`opuscule` CELT 3×
//! decimation, zero `rubato`), `80`-frame pre-roll burst staging, overlap
//! clamping, bounded PLC (`<= 2` frames + cosine-tapered zero `3..=4`), and
//! `+14.0 dB` makeup gain + `-6/-3 dBFS` soft-knee limiter.

#![deny(unsafe_code)]

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use crate::audio::{CaptureInstant, duration_for_frames};

use super::doap::OpusFrame;

pub(crate) const SAMPLE_RATE: u32 = 16_000;
pub(super) const FRAME_SAMPLES: usize = 320;
const MAX_OPUS_PCM_SAMPLES: usize = 960;
pub(super) const PREROLL_STAGE_FRAMES: usize = 80;
const PREROLL_MAX_SAMPLES: usize = PREROLL_STAGE_FRAMES * FRAME_SAMPLES;

pub(super) const BURST_MAX_WAIT: Duration = Duration::from_millis(280);
const COLD_SINGLE_FRAME_WAIT: Duration = Duration::from_millis(40);
const LIVE_DRIFT_REANCHOR: Duration = Duration::from_millis(45);
const MAX_SLEW_DRIFT: Duration = Duration::from_millis(500);

const MAX_PLC_FRAMES: u16 = 2;
const MAX_GAP_FRAMES: u16 = 4;
const TAPER_SAMPLES: usize = 32;

const MIC_GAIN: f32 = 5.011_872_3; // +14.0 dB
const LIMIT_KNEE: f32 = 0.501_187_2; // -6.0 dBFS
const LIMIT_CEILING: f32 = 0.707_945_76; // -3.0 dBFS

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct DecodeStats {
    pub decoded_frames: u64,
    pub concealed_frames: u64,
    pub tapered_zero_frames: u64,
    pub gap_restarts: u64,
    pub decode_errors: u64,
    pub decode_panics: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StageMode {
    Idle,
    BurstStaging {
        first_ntf_at: Option<Instant>,
        saw_multi_frame: bool,
        staged_frames: usize,
    },
    LiveStreaming,
}

struct CodecCore {
    decoder: opuscule::Decoder,
    expected_seq: Option<u16>,
    last_tail_sample: f32,
    stats: DecodeStats,
}

impl CodecCore {
    fn new() -> Self {
        Self {
            decoder: new_decoder(),
            expected_seq: None,
            last_tail_sample: 0.0,
            stats: DecodeStats::default(),
        }
    }

    fn reset_session(&mut self) {
        if self.stats.decode_errors > 0
            || self.stats.decode_panics > 0
            || self.stats.gap_restarts > 0
        {
            tracing::debug!(
                decoded = self.stats.decoded_frames,
                concealed = self.stats.concealed_frames,
                tapered = self.stats.tapered_zero_frames,
                restarts = self.stats.gap_restarts,
                errors = self.stats.decode_errors,
                panics = self.stats.decode_panics,
                "AirPods Opus decoder session summary"
            );
        }
        self.decoder = new_decoder();
        self.expected_seq = None;
        self.last_tail_sample = 0.0;
    }

    fn decode_sequenced(
        &mut self,
        frame: OpusFrame<'_>,
        out: &mut Vec<f32>,
        in_burst: bool,
    ) -> bool {
        let mut restarted = false;
        if let Some(expected) = self.expected_seq {
            let gap = frame.frame_seq.wrapping_sub(expected);
            if gap >= 0x8000 {
                // Duplicate or out-of-order historical packet; drop cleanly.
                return false;
            }
            if (1..=MAX_GAP_FRAMES).contains(&gap) {
                let plc = gap.min(MAX_PLC_FRAMES);
                for _ in 0..plc {
                    if self.push_decoded_packet(None, out) {
                        self.stats.concealed_frames += 1;
                    } else {
                        self.stats.tapered_zero_frames += 1;
                    }
                }
                for _ in 0..gap.saturating_sub(MAX_PLC_FRAMES) {
                    self.push_tapered_zero_frame(out);
                    self.stats.tapered_zero_frames += 1;
                }
            } else if gap > MAX_GAP_FRAMES {
                self.decoder = new_decoder();
                self.last_tail_sample = 0.0;
                self.stats.gap_restarts += 1;
                restarted = true;
                if in_burst {
                    out.clear();
                }
            }
        }
        let _ = self.push_decoded_packet(Some(frame.data), out);
        self.expected_seq = Some(frame.frame_seq.wrapping_add(1));
        if in_burst && out.len() > PREROLL_MAX_SAMPLES {
            out.drain(..out.len() - PREROLL_MAX_SAMPLES);
        }
        restarted
    }

    fn push_decoded_packet(&mut self, packet: Option<&[u8]>, out: &mut Vec<f32>) -> bool {
        let mut pcm = [0.0_f32; MAX_OPUS_PCM_SAMPLES];
        let cap = if packet.is_some() {
            MAX_OPUS_PCM_SAMPLES
        } else {
            FRAME_SAMPLES
        };
        let decoder = &mut self.decoder;
        let result = catch_unwind(AssertUnwindSafe(|| {
            decoder.decode(packet, &mut pcm[..cap], false)
        }));
        match result {
            Ok(Ok(n)) if (1..=cap).contains(&n) => {
                for sample in &mut pcm[..n] {
                    *sample = gain_and_limit(*sample);
                }
                self.last_tail_sample = pcm[n - 1];
                if packet.is_some() {
                    self.stats.decoded_frames += 1;
                }
                out.extend_from_slice(&pcm[..n]);
                true
            }
            Ok(Ok(_)) | Ok(Err(_)) => {
                if packet.is_some() {
                    self.stats.decode_errors += 1;
                }
                self.push_tapered_zero_frame(out);
                false
            }
            Err(_) => {
                self.decoder = new_decoder();
                self.stats.decode_panics += 1;
                self.push_tapered_zero_frame(out);
                false
            }
        }
    }

    fn push_tapered_zero_frame(&mut self, out: &mut Vec<f32>) {
        let start = self.last_tail_sample;
        for i in 0..FRAME_SAMPLES {
            if i < TAPER_SAMPLES && start != 0.0 {
                let phase = std::f32::consts::PI * ((i + 1) as f32 / TAPER_SAMPLES as f32);
                out.push(start * 0.5 * (1.0 + phase.cos()));
            } else {
                out.push(0.0);
            }
        }
        self.last_tail_sample = 0.0;
    }
}

pub(super) struct DecoderSession {
    core: CodecCore,
    mode: StageMode,
    burst_pcm: Vec<f32>,
    last_emitted_at: Option<CaptureInstant>,
}

impl DecoderSession {
    pub fn new() -> Self {
        Self {
            core: CodecCore::new(),
            mode: StageMode::Idle,
            burst_pcm: Vec::with_capacity(PREROLL_MAX_SAMPLES),
            last_emitted_at: None,
        }
    }

    #[cfg(test)]
    pub fn stats(&self) -> DecodeStats {
        self.core.stats
    }

    pub fn deadline(&self) -> Option<Instant> {
        match self.mode {
            StageMode::BurstStaging {
                first_ntf_at: Some(first_at),
                ..
            } => Some(first_at + BURST_MAX_WAIT),
            _ => None,
        }
    }

    pub fn flush_expired_burst(
        &mut self,
        now: Instant,
        capture_now: CaptureInstant,
    ) -> Option<(Vec<f32>, CaptureInstant)> {
        if let StageMode::BurstStaging {
            first_ntf_at: Some(first_at),
            ..
        } = self.mode
            && now.saturating_duration_since(first_at) >= BURST_MAX_WAIT
        {
            self.mode = StageMode::LiveStreaming;
            return self.flush_burst(capture_now);
        }
        None
    }

    pub fn begin_session(&mut self) {
        self.core.reset_session();
        self.burst_pcm.clear();
        self.mode = StageMode::BurstStaging {
            first_ntf_at: None,
            saw_multi_frame: false,
            staged_frames: 0,
        };
    }

    pub fn reset_all(&mut self) {
        self.begin_session();
        self.mode = StageMode::Idle;
        self.last_emitted_at = None;
    }

    pub fn ingest_notification<'a>(
        &mut self,
        frames: impl Iterator<Item = OpusFrame<'a>>,
        frame_count: usize,
        now: Instant,
        capture_now: CaptureInstant,
    ) -> Option<(Vec<f32>, CaptureInstant)> {
        if frame_count == 0 {
            return None;
        }
        if matches!(self.mode, StageMode::Idle) {
            self.begin_session();
        }

        match self.mode {
            StageMode::BurstStaging {
                mut first_ntf_at,
                mut saw_multi_frame,
                mut staged_frames,
            } => {
                let first_at = *first_ntf_at.get_or_insert(now);
                if frame_count > 1 {
                    saw_multi_frame = true;
                }
                for frame in frames {
                    self.core.decode_sequenced(frame, &mut self.burst_pcm, true);
                    staged_frames = self.burst_pcm.len() / FRAME_SAMPLES;
                }
                let elapsed = now.saturating_duration_since(first_at);
                let flush = (frame_count == 1 && saw_multi_frame)
                    || (frame_count == 1 && elapsed >= COLD_SINGLE_FRAME_WAIT)
                    || staged_frames >= PREROLL_STAGE_FRAMES
                    || elapsed >= BURST_MAX_WAIT;
                if flush {
                    self.mode = StageMode::LiveStreaming;
                    self.flush_burst(capture_now)
                } else {
                    self.mode = StageMode::BurstStaging {
                        first_ntf_at,
                        saw_multi_frame,
                        staged_frames,
                    };
                    None
                }
            }
            StageMode::LiveStreaming => {
                let mut out = Vec::with_capacity(frame_count * FRAME_SAMPLES);
                let mut restarted = false;
                for frame in frames {
                    restarted |= self.core.decode_sequenced(frame, &mut out, false);
                }
                if out.is_empty() {
                    return None;
                }
                let stamp = self.advance_live_timestamp(out.len(), capture_now, restarted);
                Some((out, stamp))
            }
            StageMode::Idle => None,
        }
    }

    fn flush_burst(&mut self, capture_now: CaptureInstant) -> Option<(Vec<f32>, CaptureInstant)> {
        let mut out =
            std::mem::replace(&mut self.burst_pcm, Vec::with_capacity(PREROLL_MAX_SAMPLES));
        if let Some(prev) = self.last_emitted_at {
            if let Some(avail) = capture_now.checked_duration_since(prev) {
                let max_samples = (avail.as_secs_f64() * f64::from(SAMPLE_RATE)).round() as usize;
                if out.len() > max_samples {
                    out.drain(..out.len() - max_samples);
                }
            } else {
                out.clear();
            }
        }
        if out.is_empty() {
            return None;
        }
        self.last_emitted_at = Some(capture_now);
        Some((out, capture_now))
    }

    fn advance_live_timestamp(
        &mut self,
        samples: usize,
        capture_now: CaptureInstant,
        restarted: bool,
    ) -> CaptureInstant {
        let step = duration_for_frames(samples, SAMPLE_RATE);
        let slew = (step / 20).max(Duration::from_micros(500));
        let next = match self.last_emitted_at {
            Some(prev) => {
                let ideal = prev.checked_add(step).unwrap_or(capture_now);
                let behind = capture_now
                    .checked_duration_since(ideal)
                    .unwrap_or(Duration::ZERO);
                let ahead = ideal
                    .checked_duration_since(capture_now)
                    .unwrap_or(Duration::ZERO);
                if (restarted && behind > Duration::ZERO) || behind > MAX_SLEW_DRIFT {
                    capture_now
                } else if behind > LIVE_DRIFT_REANCHOR {
                    ideal.checked_add(slew).unwrap_or(capture_now)
                } else if ahead > LIVE_DRIFT_REANCHOR {
                    prev.checked_add(step.saturating_sub(slew).max(Duration::from_millis(1)))
                        .unwrap_or(ideal)
                } else {
                    ideal
                }
            }
            None => capture_now,
        };
        self.last_emitted_at = Some(next);
        next
    }
}

fn new_decoder() -> opuscule::Decoder {
    opuscule::Decoder::new(opuscule::SampleRate::Hz16000, opuscule::Channels::Mono)
}

/// Applies `+14.0 dB` linear makeup gain and a C1-continuous soft-knee limiter
/// (`-6 dBFS` knee, `-3 dBFS` ceiling), clamping non-finite values to `0.0`.
pub(super) fn gain_and_limit(sample: f32) -> f32 {
    let y = sample * MIC_GAIN;
    if !y.is_finite() {
        return 0.0;
    }
    let abs = y.abs();
    if abs <= LIMIT_KNEE {
        return y;
    }
    let headroom = LIMIT_CEILING - LIMIT_KNEE;
    let excess = abs - LIMIT_KNEE;
    let compressed = LIMIT_KNEE + headroom * (excess / (excess + headroom));
    compressed.min(LIMIT_CEILING).copysign(y)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SILENCE_0B8: [u8; 3] = [184, 255, 254];
    const QUIET_F0: [u8; 51] = [
        184, 181, 17, 52, 177, 160, 53, 63, 10, 153, 71, 186, 87, 240, 112, 238, 27, 195, 159, 44,
        34, 137, 242, 124, 192, 175, 63, 119, 149, 160, 79, 127, 203, 53, 15, 147, 44, 21, 248,
        250, 200, 202, 26, 134, 150, 2, 160, 177, 140, 119, 173,
    ];
    const QUIET_F1: [u8; 51] = [
        184, 178, 177, 252, 218, 154, 182, 28, 139, 145, 52, 158, 70, 36, 7, 47, 23, 62, 216, 83,
        55, 13, 233, 233, 204, 150, 30, 50, 241, 15, 156, 83, 171, 124, 221, 140, 17, 253, 233, 36,
        33, 161, 241, 4, 85, 168, 0, 1, 80, 23, 173,
    ];
    const SPEECH_F0: [u8; 80] = [
        184, 180, 102, 158, 63, 149, 216, 229, 101, 227, 44, 40, 78, 33, 14, 187, 17, 41, 82, 25,
        227, 232, 97, 120, 233, 197, 198, 87, 212, 186, 239, 214, 216, 10, 239, 165, 140, 83, 6,
        168, 170, 188, 72, 17, 89, 199, 75, 165, 78, 81, 42, 204, 104, 199, 60, 130, 236, 135, 142,
        173, 39, 233, 37, 166, 101, 236, 175, 118, 63, 186, 69, 113, 132, 84, 0, 15, 49, 242, 103,
        173,
    ];
    const SPEECH_F1: [u8; 80] = [
        184, 178, 142, 42, 94, 233, 168, 120, 163, 55, 85, 111, 22, 172, 159, 108, 22, 114, 215,
        192, 53, 123, 157, 96, 34, 72, 91, 54, 61, 231, 176, 161, 180, 185, 65, 57, 98, 140, 140,
        202, 88, 225, 105, 219, 2, 176, 245, 183, 201, 78, 128, 28, 173, 17, 188, 68, 109, 139,
        154, 85, 251, 253, 147, 178, 226, 39, 130, 176, 141, 55, 182, 253, 115, 152, 186, 121, 55,
        247, 185, 173,
    ];
    const LOUD_F0: [u8; 80] = [
        184, 181, 14, 16, 64, 196, 120, 69, 85, 155, 216, 36, 143, 203, 85, 98, 157, 118, 26, 71,
        3, 235, 79, 90, 156, 248, 27, 39, 152, 77, 70, 227, 218, 177, 218, 193, 132, 147, 242, 208,
        26, 175, 18, 2, 135, 248, 233, 116, 169, 202, 37, 89, 141, 24, 231, 144, 93, 144, 241, 213,
        164, 253, 36, 180, 204, 188, 135, 199, 46, 87, 233, 17, 132, 84, 48, 30, 67, 228, 167, 173,
    ];
    const LOUD_F1: [u8; 80] = [
        184, 177, 174, 135, 240, 9, 86, 125, 93, 94, 126, 102, 27, 207, 30, 40, 240, 201, 242, 19,
        52, 127, 60, 183, 3, 85, 111, 108, 230, 71, 195, 232, 29, 119, 208, 183, 173, 152, 143,
        184, 247, 245, 220, 202, 254, 151, 200, 140, 238, 205, 111, 155, 177, 156, 122, 211, 253,
        84, 52, 185, 5, 191, 193, 132, 34, 95, 29, 66, 52, 222, 240, 40, 142, 0, 65, 251, 254, 28,
        119, 173,
    ];

    fn rms_dbfs(samples: &[f32]) -> f32 {
        let ms = samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32;
        if ms <= 0.0 {
            f32::NEG_INFINITY
        } else {
            10.0 * ms.log10()
        }
    }

    #[test]
    fn toc_0xb8_decodes_320_samples_with_exact_silence_and_gain_margins() {
        let mut dec = DecoderSession::new();
        let mut out = Vec::new();
        assert!(dec.core.push_decoded_packet(Some(&SILENCE_0B8), &mut out));
        assert_eq!(out.len(), 320);
        assert!(out.iter().all(|&x| x == 0.0));

        // Quiet (-51.2 dBFS pre-gain -> ~ -37.2 dBFS post-gain, safely above -50 dBFS gate).
        let mut dec = DecoderSession::new();
        out.clear();
        dec.core.push_decoded_packet(Some(&QUIET_F0), &mut out);
        dec.core.push_decoded_packet(Some(&QUIET_F1), &mut out);
        let q_dbfs = rms_dbfs(&out[320..640]);
        assert!(q_dbfs > -40.0 && q_dbfs < -35.0, "quiet dbfs={q_dbfs}");

        // Speech (-32.9 dBFS pre-gain -> ~ -18.9 dBFS post-gain, 0 limited samples).
        let mut dec = DecoderSession::new();
        out.clear();
        dec.core.push_decoded_packet(Some(&SPEECH_F0), &mut out);
        dec.core.push_decoded_packet(Some(&SPEECH_F1), &mut out);
        let s_dbfs = rms_dbfs(&out[320..640]);
        assert!(s_dbfs > -21.0 && s_dbfs < -17.0, "speech dbfs={s_dbfs}");
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < LIMIT_KNEE));

        // Loud signal engages soft-knee limiter and never exceeds -3 dBFS ceiling.
        let mut dec = DecoderSession::new();
        out.clear();
        dec.core.push_decoded_packet(Some(&LOUD_F0), &mut out);
        dec.core.push_decoded_packet(Some(&LOUD_F1), &mut out);
        let peak = out.iter().map(|x| x.abs()).fold(0.0_f32, f32::max);
        assert!(peak > LIMIT_KNEE && peak <= LIMIT_CEILING, "peak={peak}");
        assert_eq!(gain_and_limit(f32::NAN), 0.0);
        assert_eq!(gain_and_limit(f32::INFINITY), 0.0);
    }

    #[test]
    fn non_20ms_opus_frames_decode_cleanly_and_error_fallback_cosine_tapers() {
        let mut dec = DecoderSession::new();
        let mut out = Vec::new();
        // TOC `0xB0` = CELT FB 10 ms mono (160 samples at 16 kHz); `0xB9` = two 20 ms frames (640 samples).
        assert!(
            dec.core
                .push_decoded_packet(Some(&[0xB0, 255, 254]), &mut out)
        );
        assert_eq!(out.len(), 160);
        assert_eq!(dec.stats().decode_errors, 0);

        out.clear();
        assert!(
            dec.core
                .push_decoded_packet(Some(&[0xB9, 255, 254]), &mut out)
        );
        assert_eq!(out.len(), 640);
        assert_eq!(dec.stats().decode_errors, 0);

        // Corrupt RFC 6716 code-3 M=0 packet (`0xBB, 0x00`) fails decode and tapers smoothly
        // from `last_tail_sample` instead of popping to 0.0.
        out.clear();
        dec.core.last_tail_sample = 0.4;
        assert!(!dec.core.push_decoded_packet(Some(&[0xBB, 0x00]), &mut out));
        assert_eq!(dec.stats().decode_errors, 1);
        assert_eq!(out.len(), 320);
        assert!(out[0] > 0.35 && out[0] < 0.4, "out[0]={}", out[0]);
        assert_eq!(out[TAPER_SAMPLES], 0.0);
    }

    #[test]
    fn burst_staging_exposes_deadline_flushes_when_stalled_and_clamps_overlap() {
        let mut dec = DecoderSession::new();
        dec.begin_session();
        assert_eq!(dec.deadline(), None);

        let t0 = Instant::now();
        let c0 = CaptureInstant::from_nanos(10_000_000_000);
        let two = [
            OpusFrame {
                frame_seq: 1,
                data: &SPEECH_F0,
            },
            OpusFrame {
                frame_seq: 2,
                data: &SPEECH_F1,
            },
        ];
        assert!(
            dec.ingest_notification(two.into_iter(), 2, t0, c0)
                .is_none()
        );
        assert_eq!(dec.deadline(), Some(t0 + BURST_MAX_WAIT));
        assert!(
            dec.flush_expired_burst(t0 + Duration::from_millis(279), c0)
                .is_none()
        );
        let (stalled_burst, _) = dec
            .flush_expired_burst(t0 + BURST_MAX_WAIT, c0 + BURST_MAX_WAIT)
            .expect("stalled burst flushes at BURST_MAX_WAIT");
        assert_eq!(stalled_burst.len(), 2 * 320);
        assert_eq!(dec.deadline(), None);

        // Full 63-frame burst + rapid re-press overlap clamping.
        let mut dec = DecoderSession::new();
        dec.begin_session();
        let mut seq = 100_u16;
        for n in 0..12 {
            let batch: Vec<_> = (0..5)
                .map(|_| {
                    let f = OpusFrame {
                        frame_seq: seq,
                        data: &SPEECH_F1,
                    };
                    seq += 1;
                    f
                })
                .collect();
            assert!(
                dec.ingest_notification(
                    batch.iter().copied(),
                    batch.len(),
                    t0 + Duration::from_millis(n * 15),
                    c0,
                )
                .is_none()
            );
        }
        let two = [
            OpusFrame {
                frame_seq: seq,
                data: &SPEECH_F1,
            },
            OpusFrame {
                frame_seq: seq + 1,
                data: &SPEECH_F1,
            },
        ];
        seq += 2;
        assert!(
            dec.ingest_notification(two.into_iter(), 2, t0 + Duration::from_millis(190), c0)
                .is_none()
        );
        let one = [OpusFrame {
            frame_seq: seq,
            data: &SPEECH_F1,
        }];
        let (burst, stamp) = dec
            .ingest_notification(
                one.into_iter(),
                1,
                t0 + Duration::from_millis(210),
                c0 + Duration::from_millis(220),
            )
            .expect("burst flushes on first 1-frame steady notification");
        assert_eq!(burst.len(), 63 * 320);
        assert_eq!(stamp, c0 + Duration::from_millis(220));

        dec.begin_session();
        let mut seq2 = 500_u16;
        for _ in 0..12 {
            let batch: Vec<_> = (0..5)
                .map(|_| {
                    let f = OpusFrame {
                        frame_seq: seq2,
                        data: &SPEECH_F1,
                    };
                    seq2 += 1;
                    f
                })
                .collect();
            let _ = dec.ingest_notification(
                batch.iter().copied(),
                5,
                t0 + Duration::from_millis(500),
                c0,
            );
        }
        let one2 = [OpusFrame {
            frame_seq: seq2,
            data: &SPEECH_F1,
        }];
        let (clamped, _) = dec
            .ingest_notification(
                one2.into_iter(),
                1,
                t0 + Duration::from_millis(520),
                stamp + Duration::from_millis(300),
            )
            .unwrap();
        assert_eq!(clamped.len(), 4_800);
    }

    #[test]
    fn live_timestamp_slews_gently_instead_of_jumping_captured_from_backwards() {
        let mut dec = DecoderSession::new();
        dec.mode = StageMode::LiveStreaming;
        let c0 = CaptureInstant::from_nanos(10_000_000_000);
        dec.last_emitted_at = Some(c0 + Duration::from_millis(100));

        // Ideal is `c0 + 120ms`, which is `60ms` ahead of `capture_now = c0 + 60ms` (`> 45ms`):
        // instead of collapsing to `prev + 1ms` (`c0 + 101ms`, making `captured_from = c0 + 81ms`),
        // it slews by at most 1 ms (`c0 + 119ms`, `captured_from = c0 + 99ms`).
        let next = dec.advance_live_timestamp(320, c0 + Duration::from_millis(60), false);
        assert_eq!(next, c0 + Duration::from_millis(119));
        let captured_from = next.sub_frames(320, SAMPLE_RATE);
        assert_eq!(captured_from, c0 + Duration::from_millis(99));

        // Scheduler hiccup on lossless stream (`behind = 60ms`, `restarted = false`) slews `+1ms`
        // rather than injecting a 60 ms silence gap.
        let next2 = dec.advance_live_timestamp(320, c0 + Duration::from_millis(199), false);
        assert_eq!(next2, c0 + Duration::from_millis(140));

        // Actual sequence gap restart (`restarted = true`) snaps to `capture_now`.
        let next3 = dec.advance_live_timestamp(320, c0 + Duration::from_millis(260), true);
        assert_eq!(next3, c0 + Duration::from_millis(260));
    }

    #[test]
    fn counter_gaps_cap_plc_at_two_frames_taper_three_to_four_and_reset_above_four() {
        let mut dec = DecoderSession::new();
        dec.mode = StageMode::LiveStreaming;
        let t0 = Instant::now();
        let c0 = CaptureInstant::from_nanos(5_000_000_000);

        let _ = dec.ingest_notification(
            [OpusFrame {
                frame_seq: 10,
                data: &SPEECH_F0,
            }]
            .into_iter(),
            1,
            t0,
            c0,
        );
        let (chunk, _) = dec
            .ingest_notification(
                [OpusFrame {
                    frame_seq: 14,
                    data: &SPEECH_F1,
                }]
                .into_iter(),
                1,
                t0 + Duration::from_millis(80),
                c0 + Duration::from_millis(80),
            )
            .unwrap();
        assert_eq!(chunk.len(), 4 * 320);
        assert_eq!(dec.stats().concealed_frames, 2);
        assert_eq!(dec.stats().tapered_zero_frames, 1);

        assert!(
            dec.ingest_notification(
                [OpusFrame {
                    frame_seq: 13,
                    data: &SPEECH_F1,
                }]
                .into_iter(),
                1,
                t0 + Duration::from_millis(90),
                c0 + Duration::from_millis(90),
            )
            .is_none()
        );

        let (reset_chunk, _) = dec
            .ingest_notification(
                [OpusFrame {
                    frame_seq: 21,
                    data: &SPEECH_F0,
                }]
                .into_iter(),
                1,
                t0 + Duration::from_millis(220),
                c0 + Duration::from_millis(220),
            )
            .unwrap();
        assert_eq!(reset_chunk.len(), 320);
        assert_eq!(dec.stats().gap_restarts, 1);
    }

    #[test]
    fn fuzz_all_256_toc_bytes_and_random_malformed_frames_never_panics_or_emits_nan() {
        let mut dec = DecoderSession::new();
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next_u64 = || {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            state.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };

        let mut buf = [0_u8; 94];
        let mut out = Vec::with_capacity(MAX_OPUS_PCM_SAMPLES);
        for i in 0..10_000_usize {
            let len = (next_u64() as usize % 94) + 1;
            buf[0] = (i & 0xFF) as u8;
            for slot in &mut buf[1..len] {
                *slot = next_u64() as u8;
            }
            out.clear();
            dec.core.push_decoded_packet(Some(&buf[..len]), &mut out);
            assert!(
                (40..=MAX_OPUS_PCM_SAMPLES).contains(&out.len()),
                "unexpected decoded sample len={}",
                out.len()
            );
            assert!(
                out.iter()
                    .all(|x| x.is_finite() && x.abs() <= LIMIT_CEILING + 1e-6)
            );
        }
    }
}
