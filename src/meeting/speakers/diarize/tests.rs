use std::fs;
use std::path::{Path, PathBuf};

use super::super::campplus::Embedding;
use super::super::evidence::{Evidence, Interval, Participant, ParticipantKey, Untrusted};
use super::super::naming::{LiveNames, LiveTable, name_transcript_with};
use super::super::{Labels, NameSource, SpeakerName, VoiceCluster};
use super::DIARIZER_VERSION;
use super::cluster::{ClusteredVoices, VoiceClusterProfile, cluster_seeds};
use super::seeds::{Seed, SoloFloorHold};
use crate::meeting::entry::WordTiming;
use crate::meeting::{MeetingManifest, MeetingSource, TranscriptEntry};

pub(super) const VOICE_1: u32 = 1;
pub(super) const VOICE_2: u32 = 2;
pub(super) const VOICE_3: u32 = 3;
pub(super) const VOICE_4: u32 = 4;
const VOICE_1_LAPTOP_MIC: u32 = 11;
pub(super) const OVERLAP_1_2: u32 = 99;

#[derive(Clone, Copy)]
pub(super) struct AudioSpan {
    start_ms: u64,
    end_ms: u64,
    voice: u32,
}

pub(super) fn span(start_ms: u64, end_ms: u64, voice: u32) -> AudioSpan {
    AudioSpan {
        start_ms,
        end_ms,
        voice,
    }
}

fn wt(text: &str, start_ms: u64, end_ms: u64) -> WordTiming {
    WordTiming {
        text: text.into(),
        start_ms,
        end_ms,
    }
}

pub(super) fn temp_folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hex-diarize-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn base_manifest(imported: bool) -> MeetingManifest {
    let mut m: MeetingManifest = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "id": "1790000000000-diarize",
        "title": "Team sync",
        "status": "complete",
        "created_at_ms": 1_790_000_000_000_u64,
        "ended_at_ms": 1_790_000_120_000_u64,
        "duration_ms": 120_000,
        "system": {"file": "system.wav", "samples": 1_920_000, "dropped_packets": 0},
        "microphone": {"file": "microphone.wav", "samples": 1_920_000, "dropped_packets": 0},
        "error": null
    }))
    .unwrap();
    m.imported = imported;
    m
}

fn encode_proto_bytes(tag: u8, payload: &[u8], out: &mut Vec<u8>) {
    out.push(tag);
    let mut len = payload.len();
    while len >= 0x80 {
        out.push((len as u8) | 0x80);
        len >>= 7;
    }
    out.push(len as u8);
    out.extend_from_slice(payload);
}

/// Minimal ONNX v6 (opset 11) model computing `ReduceMean(Abs(x), axes=[1], keepdims=0)`
/// over `[1, 200, 80] -> [1, 80]` so tests exercise `CampPlus` + fbank + diarizer end-to-end.
pub(super) fn write_synthetic_onnx(path: &Path) {
    let tensor_float_type = {
        let mut tensor = Vec::new();
        tensor.extend_from_slice(&[0x08, 0x01]);
        let mut tp = Vec::new();
        encode_proto_bytes(0x0a, &tensor, &mut tp);
        tp
    };
    let value_info = |name: &[u8]| {
        let mut vi = Vec::new();
        encode_proto_bytes(0x0a, name, &mut vi);
        encode_proto_bytes(0x12, &tensor_float_type, &mut vi);
        vi
    };
    let abs_node = {
        let mut n = Vec::new();
        encode_proto_bytes(0x0a, b"x", &mut n);
        encode_proto_bytes(0x12, b"a", &mut n);
        encode_proto_bytes(0x22, b"Abs", &mut n);
        n
    };
    let reduce_node = {
        let mut axes_attr = Vec::new();
        encode_proto_bytes(0x0a, b"axes", &mut axes_attr);
        axes_attr.extend_from_slice(&[0x40, 0x01, 0xa0, 0x01, 0x07]);
        let mut keep_attr = Vec::new();
        encode_proto_bytes(0x0a, b"keepdims", &mut keep_attr);
        keep_attr.extend_from_slice(&[0x18, 0x00, 0xa0, 0x01, 0x02]);
        let mut n = Vec::new();
        encode_proto_bytes(0x0a, b"a", &mut n);
        encode_proto_bytes(0x12, b"y", &mut n);
        encode_proto_bytes(0x22, b"ReduceMean", &mut n);
        encode_proto_bytes(0x2a, &axes_attr, &mut n);
        encode_proto_bytes(0x2a, &keep_attr, &mut n);
        n
    };
    let mut graph = Vec::new();
    encode_proto_bytes(0x0a, &abs_node, &mut graph);
    encode_proto_bytes(0x0a, &reduce_node, &mut graph);
    encode_proto_bytes(0x12, b"synth_diarize_embedder", &mut graph);
    encode_proto_bytes(0x5a, &value_info(b"x"), &mut graph);
    encode_proto_bytes(0x62, &value_info(b"y"), &mut graph);

    let mut model = vec![0x08, 0x06];
    encode_proto_bytes(0x3a, &graph, &mut model);
    encode_proto_bytes(0x42, &[0x10, 11], &mut model);
    fs::write(path, model).unwrap();
}

fn room_floor(k: usize) -> f32 {
    let h = (k as u32)
        .wrapping_mul(747_796_405)
        .wrapping_add(2_891_336_453);
    let u = ((h >> 9) as f32) / ((1_u32 << 23) as f32) - 0.5;
    0.0025 * u
}

fn syllable_env(t: f32, rate_hz: f32) -> f32 {
    let s = 0.5 + 0.5 * (2.0 * std::f32::consts::PI * rate_hz * t).sin();
    0.04 + 0.96 * s * s
}

fn synth_voice_sample(voice: u32, k: usize, phase: &mut f32, phase2: &mut f32) -> f32 {
    let t = k as f32 / 16_000.0;
    let two_pi = 2.0 * std::f32::consts::PI;
    let floor = room_floor(k);
    match voice {
        VOICE_1 => {
            let env = syllable_env(t, 4.6);
            let hz = 185.0 + 28.0 * (two_pi * 5.3 * t).sin();
            *phase += two_pi * hz / 16_000.0;
            floor + env * (0.28 * phase.sin() + 0.14 * (1.6 * *phase).sin())
        }
        VOICE_1_LAPTOP_MIC => {
            let env = syllable_env(t, 4.6);
            let hz = 188.0 + 29.0 * (two_pi * 5.3 * t).sin();
            *phase += two_pi * hz / 16_000.0;
            floor + env * (0.24 * phase.sin() + 0.17 * (1.6 * *phase).sin())
        }
        VOICE_2 => {
            let env = syllable_env(t, 5.1);
            let hz = 740.0 + 95.0 * (two_pi * 6.1 * t).sin();
            *phase += two_pi * hz / 16_000.0;
            floor + env * (0.27 * phase.sin() + 0.13 * (1.35 * *phase).sin())
        }
        VOICE_3 => {
            let env = syllable_env(t, 5.6);
            let hz = 2_050.0 + 240.0 * (two_pi * 6.9 * t).sin();
            *phase += two_pi * hz / 16_000.0;
            floor + env * (0.27 * phase.sin() + 0.12 * (1.28 * *phase).sin())
        }
        VOICE_4 => {
            let env = syllable_env(t, 6.1);
            let hz = 5_100.0 + 520.0 * (two_pi * 7.7 * t).sin();
            *phase += two_pi * hz / 16_000.0;
            floor + env * (0.27 * phase.sin() + 0.11 * (1.18 * *phase).sin())
        }
        OVERLAP_1_2 => {
            // Balanced post-preemphasis speech power across low (185 Hz) and mid (740 Hz) bands.
            let env1 = syllable_env(t, 4.6);
            let env2 = syllable_env(t, 5.1);
            let hz1 = 185.0 + 28.0 * (two_pi * 5.3 * t).sin();
            let hz2 = 740.0 + 95.0 * (two_pi * 6.1 * t).sin();
            *phase += two_pi * hz1 / 16_000.0;
            *phase2 += two_pi * hz2 / 16_000.0;
            floor
                + env1 * (0.36 * phase.sin() + 0.18 * (1.6 * *phase).sin())
                + env2 * (0.14 * phase2.sin() + 0.07 * (1.35 * *phase2).sin())
        }
        _ => floor,
    }
}

pub(super) fn write_system_wav(path: &Path, total_ms: u64, spans: &[AudioSpan]) {
    let total_samples = (total_ms as usize) * 16;
    let mut pcm = vec![0.0_f32; total_samples];
    for span in spans {
        let s_idx = (span.start_ms as usize * 16).min(total_samples);
        let e_idx = (span.end_ms as usize * 16).min(total_samples);
        let mut p1 = 0.0_f32;
        let mut p2 = 0.0_f32;
        for (k, slot) in pcm[s_idx..e_idx].iter_mut().enumerate() {
            *slot += synth_voice_sample(span.voice, k, &mut p1, &mut p2);
        }
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for sample in pcm {
        writer.write_sample(sample).unwrap();
    }
    writer.finalize().unwrap();
}

pub(super) fn sys(start_ms: u64, end_ms: u64, text: &str) -> TranscriptEntry {
    TranscriptEntry::new(MeetingSource::System, start_ms, end_ms, text)
}

fn mic(start_ms: u64, end_ms: u64, text: &str) -> TranscriptEntry {
    TranscriptEntry::new(MeetingSource::Microphone, start_ms, end_ms, text)
}

fn make_192d_seed(
    start_ms: u64,
    basis: usize,
    channel_bias: f32,
    jitter: f32,
    floor: Option<u32>,
) -> Seed {
    let mut v = vec![0.0_f32; 192];
    v[basis * 12] = 1.0;
    v[basis * 12 + 1] = 0.35 + jitter;
    v[basis * 12 + 2] = 0.20 - jitter * 0.5;
    // Shared channel bias axis along dims 180..184
    v[180] = channel_bias;
    v[181] = channel_bias * 0.5;
    Seed {
        span: Interval::new(start_ms, start_ms + 2_500),
        embedding: Embedding::from_raw(v).unwrap(),
        half_cosine: 0.92,
        floor_holder: floor.map(ParticipantKey::numbered),
    }
}

#[test]
fn cluster_seeds_separates_2_to_4_speakers_even_with_channel_bias_and_imbalanced_talk_share() {
    // 4 speakers: S1 speaks 12 seeds (dominant host), S2..S4 speak 4 seeds each,
    // all sharing an elevated global session channel bias (lower-half raw cos ~0.30).
    let mut seeds = Vec::new();
    let mut t = 1_000_u64;
    let schedule = [
        0, 0, 1, 0, 2, 0, 3, 0, 1, 0, 2, 0, 3, 0, 1, 0, 2, 0, 3, 0, 1, 2, 3, 0,
    ];
    for (idx, &spk) in schedule.iter().enumerate() {
        let jitter = ((idx % 3) as f32 - 1.0) * 0.05;
        seeds.push(make_192d_seed(t, spk, 0.58, jitter, None));
        t += 3_000;
    }
    let clustered = cluster_seeds(&seeds);
    assert_eq!(clustered.profiles.len(), 4);
}

#[test]
fn cluster_seeds_keeps_single_speaker_and_route_switch_as_one_cluster() {
    // Single speaker across 10 turns: first 5 on headset, next 5 after switching
    // to laptop mic (moderate cosine ~0.52 step shift, zero impostor pairs < 0.45).
    let mut seeds = Vec::new();
    for i in 0..5_u64 {
        let mut v = vec![0.0_f32; 192];
        v[0] = 0.85;
        v[1] = 0.52;
        v[2 + i as usize] = 0.06;
        seeds.push(Seed {
            span: Interval::new(i * 3_500, i * 3_500 + 2_600),
            embedding: Embedding::from_raw(v).unwrap(),
            half_cosine: 0.94,
            floor_holder: None,
        });
    }
    for i in 0..5_u64 {
        let mut v = vec![0.0_f32; 192];
        v[0] = 0.82;
        v[10] = 0.57;
        v[12 + i as usize] = 0.06;
        seeds.push(Seed {
            span: Interval::new(20_000 + i * 3_500, 20_000 + i * 3_500 + 2_600),
            embedding: Embedding::from_raw(v).unwrap(),
            half_cosine: 0.93,
            floor_holder: None,
        });
    }
    let clustered = cluster_seeds(&seeds);
    assert_eq!(
        clustered.profiles.len(),
        1,
        "headset-to-laptop route switch on one speaker must stay k=1"
    );
}

#[test]
fn cannot_link_floor_holds_keep_similar_timbre_speakers_separate() {
    // Two speakers with very close timbre (cosine ~0.78) that unconstrained AHC
    // would merge, kept distinct by verified solo floor holds from p2 vs p3.
    let mut seeds = Vec::new();
    for i in 0..8_u64 {
        let is_b = i % 2 == 1;
        let mut v = vec![0.0_f32; 192];
        v[0] = 0.88;
        if is_b {
            v[1] = 0.47;
        } else {
            v[2] = 0.47;
        }
        seeds.push(Seed {
            span: Interval::new(i * 3_500, i * 3_500 + 2_800),
            embedding: Embedding::from_raw(v).unwrap(),
            half_cosine: 0.95,
            floor_holder: Some(ParticipantKey::numbered(if is_b { 3 } else { 2 })),
        });
    }
    let clustered = cluster_seeds(&seeds);
    assert_eq!(clustered.profiles.len(), 2);
}

#[test]
fn final_pass_diarizes_2_3_and_4_speakers_without_ui_evidence_and_orders_by_first_speech() {
    for speaker_count in [2_u32, 3, 4] {
        let dir = temp_folder(&format!("final-{speaker_count}spk"));
        let onnx = dir.join("model.onnx");
        write_synthetic_onnx(&onnx);

        let mut spans = Vec::new();
        let mut entries = Vec::new();
        let mut cursor = 1_000_u64;
        // 4 rounds of 2.6 s clean turns per speaker (>= 10.4 s speech & 4 seeds each),
        // interleaved with local microphone turns.
        for round in 0..4_u64 {
            entries.push(mic(cursor, cursor + 1_400, "Checking in from my mic."));
            cursor += 2_000;
            for voice in 1..=speaker_count {
                spans.push(AudioSpan {
                    start_ms: cursor,
                    end_ms: cursor + 2_600,
                    voice,
                });
                entries.push(sys(
                    cursor,
                    cursor + 2_600,
                    &format!("Round {round} update from remote participant."),
                ));
                cursor += 3_400;
            }
        }
        write_system_wav(&dir.join("system.wav"), cursor + 5_000, &spans);

        let mut manifest = base_manifest(false);
        let out = name_transcript_with(
            &dir,
            &mut manifest,
            entries,
            &[],
            false,
            true,
            Some(&onnx),
            None,
        );

        assert_eq!(manifest.diarizer_version, Some(DIARIZER_VERSION));
        assert_eq!(manifest.speakers.0.len(), speaker_count as usize);
        for (idx, spk) in manifest.speakers.0.iter().enumerate() {
            assert_eq!(spk.from, NameSource::Voice);
            assert!(spk.name.is_none());
            assert_eq!(spk.voice, VoiceCluster::numbered((idx + 1) as u32));
        }

        let labels = manifest.labels();
        let mut expected = Vec::new();
        for _ in 0..4 {
            expected.push("You".to_owned());
            for v in 1..=speaker_count {
                expected.push(format!("Speaker {v}"));
            }
        }
        let actual: Vec<String> = out
            .iter()
            .map(|e| labels.of(e).as_str().to_owned())
            .collect();
        assert_eq!(actual, expected, "speaker_count={speaker_count}");

        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn single_speaker_and_mid_call_mic_route_switch_abstain_to_them_on_calls_and_speaker_on_imports() {
    let dir = temp_folder("single-route-switch");
    let onnx = dir.join("model.onnx");
    write_synthetic_onnx(&onnx);

    let mut spans = Vec::new();
    let mut entries = Vec::new();
    let mut cursor = 1_000_u64;
    for idx in 0..8_u64 {
        let voice = if idx < 4 { VOICE_1 } else { VOICE_1_LAPTOP_MIC };
        spans.push(AudioSpan {
            start_ms: cursor,
            end_ms: cursor + 2_600,
            voice,
        });
        entries.push(sys(
            cursor,
            cursor + 2_600,
            "Solo speaker talking through the plan.",
        ));
        cursor += 3_500;
    }
    entries.push(mic(cursor, cursor + 1_500, "Got it, thanks."));
    write_system_wav(&dir.join("system.wav"), cursor + 5_000, &spans);

    // 1. Call recording: k == 1 stays Them (and You for local mic), zero bogus split.
    let mut call_manifest = base_manifest(false);
    let call_out = name_transcript_with(
        &dir,
        &mut call_manifest,
        entries.clone(),
        &[],
        false,
        true,
        Some(&onnx),
        None,
    );
    assert_eq!(call_manifest.diarizer_version, Some(DIARIZER_VERSION));
    assert!(call_manifest.speakers.is_empty());
    let call_labels: Vec<&str> = call_out
        .iter()
        .map(|e| call_manifest.labels().of(e).as_str())
        .collect();
    assert_eq!(
        call_labels,
        [
            "Them", "Them", "Them", "Them", "Them", "Them", "Them", "Them", "You"
        ]
    );

    // 2. Imported single-track audio: k == 1 stays Speaker on every turn.
    let mut import_manifest = base_manifest(true);
    let import_out = name_transcript_with(
        &dir,
        &mut import_manifest,
        entries[..8].to_vec(),
        &[],
        false,
        true,
        Some(&onnx),
        None,
    );
    assert_eq!(import_manifest.diarizer_version, Some(DIARIZER_VERSION));
    assert!(import_manifest.speakers.is_empty());
    assert!(
        import_out
            .iter()
            .all(|e| import_manifest.labels().of(e).as_str() == "Speaker")
    );

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn simultaneous_overlap_and_short_grunts_abstain_cleanly_while_bimodal_handoff_splits() {
    let dir = temp_folder("overlap-grunt-handoff");
    let onnx = dir.join("model.onnx");
    write_synthetic_onnx(&onnx);

    let mut spans = Vec::new();
    let mut entries = Vec::new();
    let mut words = Vec::new();
    let mut cursor = 1_000_u64;

    // 4 clean turns each for Voice 1 and Voice 2.
    for _ in 0..4 {
        spans.push(AudioSpan {
            start_ms: cursor,
            end_ms: cursor + 2_500,
            voice: VOICE_1,
        });
        entries.push(sys(cursor, cursor + 2_500, "First speaker clean turn."));
        words.push(Vec::new());
        cursor += 3_200;

        spans.push(AudioSpan {
            start_ms: cursor,
            end_ms: cursor + 2_500,
            voice: VOICE_2,
        });
        entries.push(sys(cursor, cursor + 2_500, "Second speaker clean turn."));
        words.push(Vec::new());
        cursor += 3_200;
    }

    // Simultaneous overlap turn (Voice 1 + Voice 2 talking together for 2.2 s).
    let ov_start = cursor;
    spans.push(span(ov_start, ov_start + 2_200, OVERLAP_1_2));
    entries.push(sys(
        ov_start,
        ov_start + 2_200,
        "Wait hold on let me finish.",
    ));
    words.push(Vec::new());
    cursor += 3_200;

    // Ultra-short 160 ms grunt ("uh").
    let grunt_start = cursor;
    spans.push(span(grunt_start, grunt_start + 160, VOICE_2));
    entries.push(sys(grunt_start, grunt_start + 160, "Uh."));
    words.push(Vec::new());
    cursor += 1_500;

    // Bimodal merged ASR entry with native word timestamps: Voice 1 -> Voice 2.
    let bi_start = cursor;
    spans.push(span(bi_start, bi_start + 1_600, VOICE_1));
    spans.push(span(bi_start + 1_800, bi_start + 3_500, VOICE_2));
    entries.push(sys(
        bi_start,
        bi_start + 3_500,
        "Thursday works well. I can own the rollout.",
    ));
    words.push(vec![
        wt("Thursday", bi_start, bi_start + 500),
        wt("works", bi_start + 520, bi_start + 1_000),
        wt("well.", bi_start + 1_020, bi_start + 1_580),
        wt("I", bi_start + 1_820, bi_start + 2_050),
        wt("can", bi_start + 2_070, bi_start + 2_350),
        wt("own", bi_start + 2_370, bi_start + 2_700),
        wt("the", bi_start + 2_720, bi_start + 2_950),
        wt("rollout.", bi_start + 2_970, bi_start + 3_480),
    ]);
    cursor += 5_000;

    write_system_wav(&dir.join("system.wav"), cursor, &spans);

    let mut manifest = base_manifest(false);
    let out = name_transcript_with(
        &dir,
        &mut manifest,
        entries,
        &words,
        false,
        true,
        Some(&onnx),
        None,
    );
    let labels = manifest.labels();

    let got_labels: Vec<&str> = out.iter().map(|e| labels.of(e).as_str()).collect();
    // 8 clean turns + 1 overlap + 1 grunt + 2 split halves = 12 entries.
    assert_eq!(
        out.len(),
        12,
        "speakers={:?}, labels={got_labels:?}",
        manifest.speakers
    );
    for pair in 0..4 {
        assert_eq!(labels.of(&out[pair * 2]).as_str(), "Speaker 1");
        assert_eq!(labels.of(&out[pair * 2 + 1]).as_str(), "Speaker 2");
    }
    assert_eq!(
        labels.of(&out[8]).as_str(),
        "Them",
        "simultaneous two-speaker overlap must abstain to Them"
    );
    assert_eq!(
        labels.of(&out[9]).as_str(),
        "Them",
        "short grunt must abstain to Them"
    );
    assert_eq!(out[10].text, "Thursday works well.");
    assert_eq!(labels.of(&out[10]).as_str(), "Speaker 1");
    assert_eq!(out[11].text, "I can own the rollout.");
    assert_eq!(labels.of(&out[11]).as_str(), "Speaker 2");

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn live_diarization_backfills_and_preserves_speaker_ids_when_late_joiner_arrives() {
    let dir = temp_folder("live-aliasing");
    let onnx = dir.join("model.onnx");
    write_synthetic_onnx(&onnx);

    let mut spans = Vec::new();
    let mut all_entries = Vec::new();

    // Early brief turn by Voice 2 at 0.4..0.95 s (too short to seed, may resolve once clustered).
    spans.push(AudioSpan {
        start_ms: 400,
        end_ms: 950,
        voice: VOICE_2,
    });
    all_entries.push(sys(400, 950, "Quick check."));

    let mut cursor = 2_000_u64;
    // Phase 1 (2..30 s): Voice 1 and Voice 2 alternate 4 turns each.
    for _ in 0..4 {
        spans.push(AudioSpan {
            start_ms: cursor,
            end_ms: cursor + 2_500,
            voice: VOICE_1,
        });
        all_entries.push(sys(cursor, cursor + 2_500, "Voice one turn."));
        cursor += 3_200;

        spans.push(AudioSpan {
            start_ms: cursor,
            end_ms: cursor + 2_500,
            voice: VOICE_2,
        });
        all_entries.push(sys(cursor, cursor + 2_500, "Voice two turn."));
        cursor += 3_200;
    }
    let phase1_len = all_entries.len();

    // Phase 2 (32..56 s, crossing the +20 s live re-cluster cadence): Voice 3 joins late
    // with 4 turns while Voice 1 & 2 continue.
    cursor = 32_000;
    for _ in 0..4 {
        spans.push(AudioSpan {
            start_ms: cursor,
            end_ms: cursor + 2_600,
            voice: VOICE_3,
        });
        all_entries.push(sys(cursor, cursor + 2_600, "Late joiner voice three."));
        cursor += 3_600;
    }
    spans.push(AudioSpan {
        start_ms: cursor,
        end_ms: cursor + 2_500,
        voice: VOICE_1,
    });
    all_entries.push(sys(cursor, cursor + 2_500, "Voice one wrap-up."));
    cursor += 4_000;

    write_system_wav(&dir.join("system.wav"), cursor, &spans);

    let table = LiveTable::default();
    let mut live = LiveNames::handing_to(table.clone());

    // Early pass with only 2 turns (< 6 seeds): stays Them with empty table.
    let early = live.name_diarized_with_model(
        &dir,
        all_entries[..3].to_vec(),
        &[],
        false,
        true,
        Some(&onnx),
    );
    assert!(early.iter().all(|e| e.speaker.is_none()));
    assert!(table.take().is_none());

    // Phase 1 pass: 2 voices confirmed.
    let pass1 = live.name_diarized_with_model(
        &dir,
        all_entries[..phase1_len].to_vec(),
        &[],
        false,
        true,
        Some(&onnx),
    );
    let table1 = table.take().expect("phase 1 publishes 2-speaker table");
    assert_eq!(table1.0.len(), 2);
    let v1_id_pass1 = pass1[1].speaker.clone().expect("voice 1 turn attributed");
    let v2_id_pass1 = pass1[2].speaker.clone().expect("voice 2 turn attributed");
    assert_ne!(v1_id_pass1, v2_id_pass1);
    let v1_label_pass1 = table1.display(&v1_id_pass1).unwrap().to_owned();
    let v2_label_pass1 = table1.display(&v2_id_pass1).unwrap().to_owned();

    // Phase 2 pass (>= 20 s later, Voice 3 joins): Voice 1 and Voice 2 keep their exact IDs & numbers!
    let pass2 =
        live.name_diarized_with_model(&dir, all_entries.clone(), &[], false, true, Some(&onnx));
    let table2 = table.take().expect("phase 2 publishes 3-speaker table");
    assert_eq!(table2.0.len(), 3);
    assert_eq!(pass2[1].speaker.as_ref(), Some(&v1_id_pass1));
    assert_eq!(pass2[2].speaker.as_ref(), Some(&v2_id_pass1));
    assert_eq!(table2.display(&v1_id_pass1), Some(v1_label_pass1.as_str()));
    assert_eq!(table2.display(&v2_id_pass1), Some(v2_label_pass1.as_str()));
    let v3_id = pass2[phase1_len]
        .speaker
        .clone()
        .expect("voice 3 attributed");
    assert_eq!(table2.display(&v3_id), Some("Speaker 3"));

    // Finalize carries live history into manifest seamlessly without flipping Speaker 1 / Speaker 2.
    let mut manifest = base_manifest(false);
    manifest.speakers = table2;
    let final_out = name_transcript_with(
        &dir,
        &mut manifest,
        all_entries,
        &[],
        false,
        true,
        Some(&onnx),
        Some(live.finish()),
    );
    assert_eq!(final_out[1].speaker.as_ref(), Some(&v1_id_pass1));
    assert_eq!(final_out[2].speaker.as_ref(), Some(&v2_id_pass1));
    assert_eq!(
        manifest.speakers.display(&v1_id_pass1),
        Some(v1_label_pass1.as_str())
    );
    assert_eq!(
        manifest.speakers.display(&v2_id_pass1),
        Some(v2_label_pass1.as_str())
    );
    assert_eq!(manifest.speakers.display(&v3_id), Some("Speaker 3"));

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn named_call_app_adapter_takes_priority_and_untrusted_evidence_falls_back_to_diarization() {
    let dir = temp_folder("adapter-priority");
    let onnx = dir.join("model.onnx");
    write_synthetic_onnx(&onnx);

    let mut spans = Vec::new();
    let mut entries = Vec::new();
    let mut cursor = 1_000_u64;
    for _ in 0..4 {
        spans.push(AudioSpan {
            start_ms: cursor,
            end_ms: cursor + 2_500,
            voice: VOICE_1,
        });
        entries.push(sys(cursor, cursor + 2_500, "First speaker turn."));
        cursor += 3_000;
        spans.push(AudioSpan {
            start_ms: cursor,
            end_ms: cursor + 2_500,
            voice: VOICE_2,
        });
        entries.push(sys(cursor, cursor + 2_500, "Second speaker turn."));
        cursor += 3_000;
    }
    write_system_wav(&dir.join("system.wav"), cursor + 3_000, &spans);

    // Case A: speakers.ndjson only has WindowHidden untrusted looks -> falls back to Layer 1 diarization.
    let no_window = [Evidence::Untrusted {
        at_ms: 1_000,
        reason: Untrusted::WindowHidden,
    }];
    let ndjson_lines: String = no_window
        .iter()
        .map(|ev| format!("{}\n", serde_json::to_string(ev).unwrap()))
        .collect();
    fs::write(dir.join("speakers.ndjson"), ndjson_lines).unwrap();

    let mut fallback_manifest = base_manifest(false);
    let fallback_out = name_transcript_with(
        &dir,
        &mut fallback_manifest,
        entries.clone(),
        &[],
        true,
        true,
        Some(&onnx),
        None,
    );
    assert_eq!(fallback_manifest.diarizer_version, Some(DIARIZER_VERSION));
    assert_eq!(fallback_manifest.speakers.0.len(), 2);
    assert_eq!(
        Labels::by_track(&fallback_manifest.speakers)
            .of(&fallback_out[0])
            .as_str(),
        "Speaker 1"
    );

    // Case B: speakers.ndjson has real call-app floor evidence naming Alice & Bob -> CallApp wins!
    let mut evs = vec![
        Evidence::Participant(Participant {
            key: ParticipantKey::numbered(1),
            name: SpeakerName::parse("Carol"),
            is_local: true,
            at_ms: 0,
        }),
        Evidence::Participant(Participant {
            key: ParticipantKey::numbered(2),
            name: SpeakerName::parse("Alice"),
            is_local: false,
            at_ms: 0,
        }),
        Evidence::Participant(Participant {
            key: ParticipantKey::numbered(3),
            name: SpeakerName::parse("Bob"),
            is_local: false,
            at_ms: 0,
        }),
    ];
    for step in 0..=(cursor / 500) {
        let at = step * 500;
        let holder = spans
            .iter()
            .find(|sp| at >= sp.start_ms + 500 && at <= sp.end_ms + 500)
            .map(|sp| ParticipantKey::numbered(if sp.voice == VOICE_1 { 2 } else { 3 }));
        evs.push(Evidence::Floor {
            at_ms: at,
            holder,
            local_speaking: false,
            took_ms: 0,
        });
    }
    let named_ndjson: String = evs
        .iter()
        .map(|ev| format!("{}\n", serde_json::to_string(ev).unwrap()))
        .collect();
    fs::write(dir.join("speakers.ndjson"), named_ndjson).unwrap();

    let mut named_manifest = base_manifest(false);
    let named_out = name_transcript_with(
        &dir,
        &mut named_manifest,
        entries,
        &[],
        true,
        true,
        Some(&onnx),
        None,
    );
    assert_eq!(named_manifest.diarizer_version, None);
    assert!(
        named_manifest
            .speakers
            .0
            .iter()
            .all(|s| s.from == NameSource::CallApp)
    );
    assert_eq!(
        Labels::by_track(&named_manifest.speakers)
            .of(&named_out[0])
            .as_str(),
        "Alice"
    );
    assert_eq!(
        Labels::by_track(&named_manifest.speakers)
            .of(&named_out[1])
            .as_str(),
        "Bob"
    );

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn biometric_embeddings_are_not_serialize_not_debug_and_never_touch_disk() {
    // 1. Compile-time negative trait assertions: inherent associated constants
    // shadow trait constants whenever `T: Serialize` or `T: Debug` holds.
    struct Guard<T>(std::marker::PhantomData<T>);
    trait NotSerialize {
        const NOT_SERIALIZE: bool = true;
    }
    impl<T> NotSerialize for Guard<T> {}
    #[allow(dead_code)]
    impl<T: serde::Serialize> Guard<T> {
        const NOT_SERIALIZE: bool = false;
    }
    trait NotDebug {
        const NOT_DEBUG: bool = true;
    }
    impl<T> NotDebug for Guard<T> {}
    #[allow(dead_code)]
    impl<T: std::fmt::Debug> Guard<T> {
        const NOT_DEBUG: bool = false;
    }

    const {
        assert!(Guard::<Embedding>::NOT_SERIALIZE);
        assert!(Guard::<Seed>::NOT_SERIALIZE);
        assert!(Guard::<VoiceClusterProfile>::NOT_SERIALIZE);
        assert!(Guard::<ClusteredVoices>::NOT_SERIALIZE);
        assert!(Guard::<SoloFloorHold>::NOT_SERIALIZE);
        assert!(Guard::<Embedding>::NOT_DEBUG);
        assert!(Guard::<Seed>::NOT_DEBUG);
        assert!(Guard::<VoiceClusterProfile>::NOT_DEBUG);
        assert!(Guard::<ClusteredVoices>::NOT_DEBUG);
        assert!(Guard::<SoloFloorHold>::NOT_DEBUG);
    }

    // 2. End-to-end disk scan: run live + final diarization, persist manifest.json,
    // and assert zero raw embedding float bytes exist in any non-WAV file in the folder.
    let dir = temp_folder("zero-biometrics-on-disk");
    let onnx = dir.join("model.onnx");
    write_synthetic_onnx(&onnx);

    let spans = [
        span(1_000, 3_600, VOICE_1),
        span(4_200, 6_800, VOICE_2),
        span(7_400, 10_000, VOICE_1),
        span(10_600, 13_200, VOICE_2),
        span(13_800, 16_400, VOICE_1),
        span(17_000, 19_600, VOICE_2),
        span(20_200, 22_800, VOICE_1),
        span(23_400, 26_000, VOICE_2),
    ];
    let entries: Vec<TranscriptEntry> = spans
        .iter()
        .map(|s| {
            sys(
                s.start_ms,
                s.end_ms,
                "Checking biometric privacy invariant.",
            )
        })
        .collect();
    let wav_path = dir.join("system.wav");
    write_system_wav(&wav_path, 30_000, &spans);

    // Capture the actual RAM embedding bytes of the first turn to search for on disk.
    let embedder = super::super::voiceprints::shared_embedder(&onnx).unwrap();
    let mut reader = super::super::voiceprints::WavSpanReader::open(&wav_path).unwrap();
    let mut cache = super::super::voiceprints::SessionVoiceCache::default();
    let (sample_emb, _) = cache
        .embed_span(&embedder, &mut reader, 1_000, 3_600)
        .unwrap();
    let needle_16_bytes: Vec<u8> = sample_emb.as_slice()[..4]
        .iter()
        .flat_map(|f| f.to_le_bytes())
        .collect();

    let mut live = LiveNames::handing_to(LiveTable::default());
    let _ = live.name_diarized_with_model(&dir, entries.clone(), &[], false, true, Some(&onnx));
    let mut manifest = base_manifest(false);
    let out = name_transcript_with(
        &dir,
        &mut manifest,
        entries,
        &[],
        false,
        true,
        Some(&onnx),
        Some(live.finish()),
    );
    assert_eq!(manifest.speakers.0.len(), 2);

    let manifest_bytes = serde_json::to_vec_pretty(&manifest).unwrap();
    fs::write(dir.join("manifest.json"), &manifest_bytes).unwrap();
    let transcript_ndjson: Vec<u8> = out
        .iter()
        .flat_map(|e| {
            let mut v = serde_json::to_vec(e).unwrap();
            v.push(b'\n');
            v
        })
        .collect();
    fs::write(dir.join("transcript.ndjson"), &transcript_ndjson).unwrap();

    // speakers.ndjson was never even created by pure-audio diarization, and no file
    // in the folder (outside system.wav / model.onnx) contains embedding bytes or fields.
    assert!(!dir.join("speakers.ndjson").exists());
    for item in fs::read_dir(&dir).unwrap() {
        let path = item.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy();
        if name.ends_with(".wav") || name.ends_with(".onnx") {
            continue;
        }
        let bytes = fs::read(&path).unwrap();
        assert!(
            !bytes
                .windows(needle_16_bytes.len())
                .any(|w| w == needle_16_bytes.as_slice()),
            "biometric bytes leaked into {name}"
        );
        let text = String::from_utf8_lossy(&bytes);
        for forbidden in ["embedding", "centroid", "voiceprint", "cohort"] {
            assert!(
                !text.to_ascii_lowercase().contains(forbidden),
                "forbidden field {forbidden:?} found in {name}"
            );
        }
    }

    fs::remove_dir_all(&dir).unwrap();
}
