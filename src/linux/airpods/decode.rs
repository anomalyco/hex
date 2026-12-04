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
pub(super) const PREROLL_STAGE_FRAMES: usize = 80;
const PREROLL_MAX_SAMPLES: usize = PREROLL_STAGE_FRAMES * FRAME_SAMPLES;

const BURST_MAX_WAIT: Duration = Duration::from_millis(280);
const COLD_SINGLE_FRAME_WAIT: Duration = Duration::from_millis(40);
const LIVE_DRIFT_REANCHOR: Duration = Duration::from_millis(45);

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

pub(super) struct DecoderSession {
    decoder: opuscule::Decoder,
    mode: StageMode,
    burst_pcm: Vec<f32>,
    expected_seq: Option<u16>,
    last_tail_sample: f32,
    last_emitted_at: Option<CaptureInstant>,
    pub stats: DecodeStats,
}

impl DecoderSession {
    pub fn new() -> Self {
        Self {
            decoder: new_decoder(),
            mode: StageMode::Idle,
            burst_pcm: Vec::with_capacity(PREROLL_MAX_SAMPLES),
            expected_seq: None,
            last_tail_sample: 0.0,
            last_emitted_at: None,
            stats: DecodeStats::default(),
        }
    }

    pub fn begin_session(&mut self) {
        self.decoder = new_decoder();
        self.burst_pcm.clear();
        self.expected_seq = None;
        self.last_tail_sample = 0.0;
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
                    self.decode_sequenced(frame, true);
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
                for frame in frames {
                    self.decode_sequenced_into(frame, &mut out, false);
                }
                if out.is_empty() {
                    return None;
                }
                let stamp = self.advance_live_timestamp(out.len(), capture_now);
                Some((out, stamp))
            }
            StageMode::Idle => None,
        }
    }

    pub fn flush_on_stop(
        &mut self,
        capture_now: CaptureInstant,
    ) -> Option<(Vec<f32>, CaptureInstant)> {
        let out = if matches!(self.mode, StageMode::BurstStaging { .. }) {
            self.flush_burst(capture_now)
        } else {
            None
        };
        self.mode = StageMode::Idle;
        out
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
    ) -> CaptureInstant {
        let step = duration_for_frames(samples, SAMPLE_RATE);
        let next = match self.last_emitted_at {
            Some(prev) => {
                let ideal = prev.checked_add(step).unwrap_or(capture_now);
                let behind = capture_now
                    .checked_duration_since(ideal)
                    .unwrap_or(Duration::ZERO);
                let ahead = ideal
                    .checked_duration_since(capture_now)
                    .unwrap_or(Duration::ZERO);
                if behind > LIVE_DRIFT_REANCHOR {
                    capture_now
                } else if ahead > LIVE_DRIFT_REANCHOR {
                    prev.checked_add(Duration::from_millis(1)).unwrap_or(ideal)
                } else {
                    ideal
                }
            }
            None => capture_now,
        };
        self.last_emitted_at = Some(next);
        next
    }

    fn decode_sequenced(&mut self, frame: OpusFrame<'_>, into_burst: bool) -> bool {
        let mut scratch = std::mem::take(&mut self.burst_pcm);
        let restarted = self.decode_sequenced_into(frame, &mut scratch, into_burst);
        if into_burst && scratch.len() > PREROLL_MAX_SAMPLES {
            scratch.drain(..scratch.len() - PREROLL_MAX_SAMPLES);
        }
        self.burst_pcm = scratch;
        restarted
    }

    fn decode_sequenced_into(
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
                    self.push_decoded_packet(None, out);
                    self.stats.concealed_frames += 1;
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
        self.push_decoded_packet(Some(frame.data), out);
        self.expected_seq = Some(frame.frame_seq.wrapping_add(1));
        restarted
    }

    fn push_decoded_packet(&mut self, packet: Option<&[u8]>, out: &mut Vec<f32>) {
        let mut pcm = [0.0_f32; FRAME_SAMPLES];
        let decoder = &mut self.decoder;
        let result = catch_unwind(AssertUnwindSafe(|| decoder.decode(packet, &mut pcm, false)));
        match result {
            Ok(Ok(FRAME_SAMPLES)) => {
                for sample in &mut pcm {
                    *sample = gain_and_limit(*sample);
                }
                self.last_tail_sample = pcm[FRAME_SAMPLES - 1];
                if packet.is_some() {
                    self.stats.decoded_frames += 1;
                }
            }
            Ok(Ok(_)) | Ok(Err(_)) => {
                pcm.fill(0.0);
                self.last_tail_sample = 0.0;
                self.stats.decode_errors += 1;
            }
            Err(_) => {
                self.decoder = new_decoder();
                pcm.fill(0.0);
                self.last_tail_sample = 0.0;
                self.stats.decode_panics += 1;
            }
        }
        out.extend_from_slice(&pcm);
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
        dec.push_decoded_packet(Some(&SILENCE_0B8), &mut out);
        assert_eq!(out.len(), 320);
        assert!(out.iter().all(|&x| x == 0.0));

        // Quiet (-51.2 dBFS pre-gain -> ~ -37.2 dBFS post-gain, safely above -50 dBFS gate).
        let mut dec = DecoderSession::new();
        out.clear();
        dec.push_decoded_packet(Some(&QUIET_F0), &mut out);
        dec.push_decoded_packet(Some(&QUIET_F1), &mut out);
        let q_dbfs = rms_dbfs(&out[320..640]);
        assert!(q_dbfs > -40.0 && q_dbfs < -35.0, "quiet dbfs={q_dbfs}");

        // Speech (-32.9 dBFS pre-gain -> ~ -18.9 dBFS post-gain, 0 limited samples).
        let mut dec = DecoderSession::new();
        out.clear();
        dec.push_decoded_packet(Some(&SPEECH_F0), &mut out);
        dec.push_decoded_packet(Some(&SPEECH_F1), &mut out);
        let s_dbfs = rms_dbfs(&out[320..640]);
        assert!(s_dbfs > -21.0 && s_dbfs < -17.0, "speech dbfs={s_dbfs}");
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < LIMIT_KNEE));

        // Loud signal engages soft-knee limiter and never exceeds -3 dBFS ceiling.
        let mut dec = DecoderSession::new();
        out.clear();
        dec.push_decoded_packet(Some(&LOUD_F0), &mut out);
        dec.push_decoded_packet(Some(&LOUD_F1), &mut out);
        let peak = out.iter().map(|x| x.abs()).fold(0.0_f32, f32::max);
        assert!(peak > LIMIT_KNEE && peak <= LIMIT_CEILING, "peak={peak}");
        assert_eq!(gain_and_limit(f32::NAN), 0.0);
        assert_eq!(gain_and_limit(f32::INFINITY), 0.0);
    }

    #[test]
    fn burst_staging_flushes_63_frames_and_clamps_overlap_on_rapid_repress() {
        let mut dec = DecoderSession::new();
        dec.begin_session();
        let t0 = Instant::now();
        let c0 = CaptureInstant::from_nanos(10_000_000_000);

        // 12 notifications × 5 frames = 60 frames staged without premature flush.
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
        // Notification #13 has 2 frames (total 62), still staging; #14 has 1 steady frame (total 63) -> flushes!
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

        // Rapid re-press 300 ms later: a new 63-frame (1,260 ms) burst is clamped to 300 ms (4,800 samples).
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
    fn counter_gaps_cap_plc_at_two_frames_taper_three_to_four_and_reset_above_four() {
        let mut dec = DecoderSession::new();
        dec.mode = StageMode::LiveStreaming;
        let t0 = Instant::now();
        let c0 = CaptureInstant::from_nanos(5_000_000_000);

        // Frame 10 -> Frame 14 (gap of 3 missing frames: 11, 12, 13 => 2 PLC + 1 tapered zero + 1 real = 4 * 320).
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
        assert_eq!(dec.stats.concealed_frames, 2);
        assert_eq!(dec.stats.tapered_zero_frames, 1);

        // Duplicate frame 13 (`gap >= 0x8000`) is dropped cleanly.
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

        // Gap of 6 (`15..=20` missing, frame 21 arrives) resets decoder without synthesizing 6 frames.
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
        assert_eq!(dec.stats.gap_restarts, 1);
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
        let mut out = Vec::with_capacity(320);
        for i in 0..10_000_usize {
            let len = (next_u64() as usize % 94) + 1;
            buf[0] = (i & 0xFF) as u8;
            for slot in &mut buf[1..len] {
                *slot = next_u64() as u8;
            }
            out.clear();
            dec.push_decoded_packet(Some(&buf[..len]), &mut out);
            assert_eq!(out.len(), 320);
            assert!(
                out.iter()
                    .all(|x| x.is_finite() && x.abs() <= LIMIT_CEILING + 1e-6)
            );
        }
    }
}
