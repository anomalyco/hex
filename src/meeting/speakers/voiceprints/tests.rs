use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use super::super::calibrate::Calibration;
use super::super::campplus::Embedding;
use super::super::evidence::{Evidence, Interval, Participant, ParticipantKey};
use super::super::fbank::{FbankExtractor, MEL_BINS, SignalStats};
use super::super::floor::{Floor, Roster};
use super::super::resolve::{Attribution, CONTINUOUS_GAP_MS, Said, Why, WhyNot};
use super::bank::VoiceBank;
use super::{
    LocalOverlapIndex, MAX_CACHED_SPANS, SessionVoiceCache, UtteranceSignals,
    decide_unnamed_speaker, decide_unnamed_speaker_with_signals, merge_voice_attributions,
    refine_with_voiceprints,
};
use crate::meeting::{MeetingSource, SpeakerName, TranscriptEntry};

fn unit_emb(x: f32, y: f32, z: f32) -> Embedding {
    Embedding::from_raw(vec![x, y, z]).unwrap()
}

fn synth_emb(dim: usize, seed: u64) -> Embedding {
    let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    let mut v = Vec::with_capacity(dim);
    for _ in 0..dim {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let u = ((state >> 33) as f32) / ((1_u64 << 30) as f32) - 1.0;
        v.push(u);
    }
    Embedding::from_raw(v).unwrap()
}

fn mix_emb(a: &Embedding, wa: f32, b: &Embedding, wb: f32) -> Embedding {
    let v: Vec<f32> = a
        .as_slice()
        .iter()
        .zip(b.as_slice())
        .map(|(x, y)| wa * x + wb * y)
        .collect();
    Embedding::from_raw(v).unwrap()
}

#[test]
fn session_cache_evicts_older_half_at_cap_and_clears_on_directory_change() {
    let mut cache = SessionVoiceCache::default();
    let dir_a = PathBuf::from("/tmp/meeting-a");
    let dir_b = PathBuf::from("/tmp/meeting-b");
    cache.reset_for(&dir_a);
    for i in 0..=MAX_CACHED_SPANS {
        let s = (i as u64) * 100;
        cache.insert_bounded(
            (s, s + 80, false),
            (unit_emb(1.0, 0.0, 0.0), SignalStats::default()),
        );
    }
    assert!(cache.spans.len() < MAX_CACHED_SPANS);
    assert!(cache.spans.contains_key(&(
        (MAX_CACHED_SPANS as u64) * 100,
        (MAX_CACHED_SPANS as u64) * 100 + 80,
        false,
    )));
    assert!(!cache.spans.contains_key(&(0, 80, false)));
    cache.reset_for(&dir_b);
    assert!(cache.spans.is_empty());
    assert!(cache.last_bank.is_none());
}

#[test]
fn bank_enrollment_and_abstention_gates_distinguish_solo_overlap_and_contradicting_ring() {
    let p2 = ParticipantKey::numbered(2);
    let p3 = ParticipantKey::numbered(3);
    let mut candidates = HashMap::new();
    candidates.insert(
        p2,
        vec![
            (1_500, unit_emb(1.0, 0.0, 0.0)),
            (1_500, unit_emb(0.99, 0.05, 0.0)),
            (1_500, unit_emb(0.99, -0.05, 0.0)),
            (1_500, unit_emb(1.0, 0.02, 0.0)),
        ],
    );
    candidates.insert(
        p3,
        vec![
            (1_500, unit_emb(0.0, 1.0, 0.0)),
            (1_500, unit_emb(0.05, 0.99, 0.0)),
            (1_500, unit_emb(-0.05, 0.99, 0.0)),
            (1_500, unit_emb(0.02, 1.0, 0.0)),
        ],
    );
    let bank = VoiceBank::from_candidates(&[p2, p3], &candidates);
    assert_eq!(bank.profiles.len(), 2);

    let evidence = vec![
        Evidence::Participant(Participant {
            at_ms: 0,
            key: ParticipantKey::numbered(1),
            name: SpeakerName::parse("Alex"),
            is_local: true,
        }),
        Evidence::Participant(Participant {
            at_ms: 0,
            key: p2,
            name: SpeakerName::parse("Blair"),
            is_local: false,
        }),
        Evidence::Participant(Participant {
            at_ms: 0,
            key: p3,
            name: SpeakerName::parse("Casey"),
            is_local: false,
        }),
        Evidence::Floor {
            at_ms: 0,
            holder: None,
            local_speaking: false,
            took_ms: 5,
        },
        Evidence::Floor {
            at_ms: 500,
            holder: None,
            local_speaking: false,
            took_ms: 5,
        },
        Evidence::Floor {
            at_ms: 1_000,
            holder: None,
            local_speaking: false,
            took_ms: 5,
        },
        Evidence::Floor {
            at_ms: 1_500,
            holder: None,
            local_speaking: false,
            took_ms: 5,
        },
    ];
    let roster = Roster::of(&evidence);
    let empty_floor = Floor::seen(&evidence, &roster);

    // Clear match on neutral floor names p2.
    assert_eq!(
        decide_unnamed_speaker(
            (200, 1_400),
            &unit_emb(0.98, 0.05, 0.0),
            &bank,
            (&empty_floor, &empty_floor),
            None,
        ),
        Some(p2)
    );

    // Simultaneous equal-energy overlap (y = s_A + s_B) abstains to None.
    assert_eq!(
        decide_unnamed_speaker(
            (200, 1_400),
            &unit_emb(1.0, 1.0, 0.0),
            &bank,
            (&empty_floor, &empty_floor),
            None,
        ),
        None
    );

    // Short zero-ring vocalization (< 600 ms) abstains to None.
    assert_eq!(
        decide_unnamed_speaker(
            (200, 700),
            &unit_emb(1.0, 0.0, 0.0),
            &bank,
            (&empty_floor, &empty_floor),
            None,
        ),
        None
    );
}

#[test]
fn bug2_ring_touches_best_evaluated_before_short_turn_pre_ring_veto_and_release_tail() {
    let p1 = ParticipantKey::numbered(1);
    let p2 = ParticipantKey::numbered(2);
    let p3 = ParticipantKey::numbered(3);
    let p4 = ParticipantKey::numbered(4);

    let mut candidates = HashMap::new();
    for (k, v) in [
        (p2, [1.0_f32, 0.0, 0.0, 0.0]),
        (p3, [0.45_f32, 0.893, 0.0, 0.0]),
        (p4, [0.0_f32, 0.0, 1.0, 0.0]),
    ] {
        candidates.insert(
            k,
            (0..5)
                .map(|i| {
                    let jitter = (i as f32 - 2.0) * 0.01;
                    (
                        1_600,
                        Embedding::from_raw(vec![v[0], v[1] + jitter, v[2], 0.02]).unwrap(),
                    )
                })
                .collect(),
        );
    }

    // Utterance at 1_000..2_100 ms (dur = 1_100 ms < 1_600 ms) where p2 has cos ~0.53
    // and p3 has raw_cos_2 ~0.39 -> raw_margin ~0.14 (< 0.26 pre-ring veto).
    let query = Embedding::from_raw(vec![0.53, 0.16, 0.0, 0.833]).unwrap();

    // Evidence where p2 actively holds the ring across 1_000..2_500 ms.
    let mut ev_ring = vec![
        Evidence::Participant(Participant {
            at_ms: 0,
            key: p1,
            name: SpeakerName::parse("Host"),
            is_local: true,
        }),
        Evidence::Participant(Participant {
            at_ms: 0,
            key: p2,
            name: SpeakerName::parse("River"),
            is_local: false,
        }),
        Evidence::Participant(Participant {
            at_ms: 0,
            key: p3,
            name: SpeakerName::parse("Sage"),
            is_local: false,
        }),
        Evidence::Participant(Participant {
            at_ms: 0,
            key: p4,
            name: SpeakerName::parse("Quinn"),
            is_local: false,
        }),
    ];
    for step in 0..=8 {
        let at_ms = step * 500;
        let holder = if (1_000..=3_000).contains(&at_ms) {
            Some(p2)
        } else {
            None
        };
        ev_ring.push(Evidence::Floor {
            at_ms,
            holder,
            local_speaking: false,
            took_ms: 4,
        });
    }
    let bank = VoiceBank::from_candidates_with_evidence(&[p2, p3, p4], &candidates, &ev_ring);
    let roster = Roster::of(&ev_ring);
    let seen = Floor::seen(&ev_ring, &roster);
    let heard = seen.heard(500, 1_000);
    let raw_heard = seen.heard(500, 0);

    // With p2's active ring lit, p2 is recovered despite dur < 1_600 ms and raw_margin < 0.26!
    assert_eq!(
        decide_unnamed_speaker((1_000, 2_100), &query, &bank, (&heard, &raw_heard), None),
        Some(p2)
    );

    // On a neutral floor with zero ring support, the same ambiguous short margin still abstains.
    let neutral_ev: Vec<Evidence> = ev_ring
        .iter()
        .map(|e| match e {
            Evidence::Floor { at_ms, .. } => Evidence::Floor {
                at_ms: *at_ms,
                holder: None,
                local_speaking: false,
                took_ms: 4,
            },
            other => other.clone(),
        })
        .collect();
    let neutral_seen = Floor::seen(&neutral_ev, &roster);
    assert_eq!(
        decide_unnamed_speaker(
            (1_000, 2_100),
            &query,
            &bank,
            (&neutral_seen, &neutral_seen),
            None,
        ),
        None
    );

    // Release-tail carryover: p2 stops around 2_000 ms (leaving State::Tail(p2) on `heard`
    // at 2_100..2_600 ms while `raw_heard` still holds p2), and p4 speaks cleanly at 2_100..3_200 ms
    // with cos_1 ~0.52 (< 0.58 active-contradiction wall) and low similarity to p2.
    let p4_turn = Embedding::from_raw(vec![0.05, 0.0, 0.52, 0.852]).unwrap();
    assert_eq!(
        decide_unnamed_speaker((2_100, 3_200), &p4_turn, &bank, (&heard, &raw_heard), None),
        Some(p4)
    );
}

#[test]
fn bug3_silent_lurkers_never_lock_active_unenrolled_floor_while_active_impostor_does() {
    let p1 = ParticipantKey::numbered(1);
    let p2 = ParticipantKey::numbered(2);
    let p3 = ParticipantKey::numbered(3);
    let lurker_a = ParticipantKey::numbered(4);
    let lurker_b = ParticipantKey::numbered(5);
    let active_unenrolled = ParticipantKey::numbered(6);

    let mut candidates = HashMap::new();
    candidates.insert(
        p2,
        (0..4)
            .map(|_| {
                (
                    1_600,
                    Embedding::from_raw(vec![1.0, 0.0, 0.0, 0.0]).unwrap(),
                )
            })
            .collect(),
    );
    candidates.insert(
        p3,
        (0..4)
            .map(|_| {
                (
                    1_600,
                    Embedding::from_raw(vec![0.0, 1.0, 0.0, 0.0]).unwrap(),
                )
            })
            .collect(),
    );

    let evidence = vec![
        Evidence::Participant(Participant {
            at_ms: 0,
            key: p1,
            name: SpeakerName::parse("Host"),
            is_local: true,
        }),
        Evidence::Participant(Participant {
            at_ms: 0,
            key: p2,
            name: SpeakerName::parse("Speaker Two"),
            is_local: false,
        }),
        Evidence::Participant(Participant {
            at_ms: 0,
            key: p3,
            name: SpeakerName::parse("Speaker Three"),
            is_local: false,
        }),
        Evidence::Participant(Participant {
            at_ms: 0,
            key: lurker_a,
            name: SpeakerName::parse("Muted Listener A"),
            is_local: false,
        }),
        Evidence::Participant(Participant {
            at_ms: 0,
            key: lurker_b,
            name: SpeakerName::parse("Muted Listener B"),
            is_local: false,
        }),
        Evidence::Participant(Participant {
            at_ms: 0,
            key: active_unenrolled,
            name: SpeakerName::parse("Brief Guest"),
            is_local: false,
        }),
        Evidence::Floor {
            at_ms: 2_000,
            holder: Some(p2),
            local_speaking: false,
            took_ms: 4,
        },
        // Brief Guest lit their ring once at t = 10_000 ms; lurker_a & lurker_b never lit.
        Evidence::Floor {
            at_ms: 10_000,
            holder: Some(active_unenrolled),
            local_speaking: false,
            took_ms: 4,
        },
        Evidence::Floor {
            at_ms: 90_000,
            holder: None,
            local_speaking: false,
            took_ms: 4,
        },
        Evidence::Floor {
            at_ms: 90_500,
            holder: None,
            local_speaking: false,
            took_ms: 4,
        },
        Evidence::Floor {
            at_ms: 91_000,
            holder: None,
            local_speaking: false,
            took_ms: 4,
        },
        Evidence::Floor {
            at_ms: 91_500,
            holder: None,
            local_speaking: false,
            took_ms: 4,
        },
        Evidence::Floor {
            at_ms: 92_000,
            holder: None,
            local_speaking: false,
            took_ms: 4,
        },
    ];

    let remote_keys = [p2, p3, lurker_a, lurker_b, active_unenrolled];
    let bank = VoiceBank::from_candidates_with_evidence(&remote_keys, &candidates, &evidence);

    // Within +-30 s of t = 10_000 ms, active_unenrolled is active; at t = 90_000 ms,
    // silent lurkers do NOT lock has_active_unenrolled_remote!
    assert!(bank.has_active_unenrolled_remote(15_000, 16_800));
    assert!(!bank.has_active_unenrolled_remote(90_000, 91_800));

    // A 1.8 s turn at t = 90_000 ms with cos_1 = 0.405, raw_cos_2 = 0.08
    // passes margin >= 0.09 once silent lurkers no longer clamp eff_cos_2 to 0.30!
    let roster = Roster::of(&evidence);
    let floor = Floor::seen(&evidence, &roster);
    let turn_emb = Embedding::from_raw(vec![0.405, 0.08, 0.911, 0.0]).unwrap();
    assert_eq!(
        decide_unnamed_speaker((90_000, 91_850), &turn_emb, &bank, (&floor, &floor), None),
        Some(p2)
    );
}

#[test]
fn bug4_local_mic_floor_overlap_recovers_clean_remote_interjections_and_blocks_multi_remote() {
    let local = ParticipantKey::numbered(1);
    let p2 = ParticipantKey::numbered(2);
    let p3 = ParticipantKey::numbered(3);
    let mut candidates = HashMap::new();
    candidates.insert(
        p2,
        (0..5).map(|_| (1_600, unit_emb(1.0, 0.0, 0.0))).collect(),
    );
    candidates.insert(
        p3,
        (0..5).map(|_| (1_600, unit_emb(0.0, 1.0, 0.0))).collect(),
    );

    let evidence = vec![
        Evidence::Participant(Participant {
            at_ms: 0,
            key: local,
            name: SpeakerName::parse("Host"),
            is_local: true,
        }),
        Evidence::Participant(Participant {
            at_ms: 0,
            key: p2,
            name: SpeakerName::parse("Alpha"),
            is_local: false,
        }),
        Evidence::Participant(Participant {
            at_ms: 0,
            key: p3,
            name: SpeakerName::parse("Beta"),
            is_local: false,
        }),
        // At 1_000..2_500 ms: local user holds Slack's ring cleanly (holder: Some(local)).
        Evidence::Floor {
            at_ms: 1_000,
            holder: Some(local),
            local_speaking: true,
            took_ms: 4,
        },
        Evidence::Floor {
            at_ms: 1_500,
            holder: Some(local),
            local_speaking: true,
            took_ms: 4,
        },
        Evidence::Floor {
            at_ms: 2_000,
            holder: Some(local),
            local_speaking: true,
            took_ms: 4,
        },
        // At 5_000..6_000 ms: local_speaking is true AND holder is None (>= 2 remote tiles lit!).
        Evidence::Floor {
            at_ms: 5_000,
            holder: None,
            local_speaking: true,
            took_ms: 4,
        },
        Evidence::Floor {
            at_ms: 5_500,
            holder: None,
            local_speaking: true,
            took_ms: 4,
        },
    ];
    let roster = Roster::of(&evidence);
    let floor = Floor::seen(&evidence, &roster);
    let local_idx = LocalOverlapIndex::from_evidence(&evidence, &roster);
    let bank = VoiceBank::from_candidates_with_evidence(&[p2, p3], &candidates, &evidence);

    assert!(local_idx.is_clean_local_overlap(1_200, 1_680));
    assert!(!local_idx.is_clean_local_overlap(5_100, 5_580));

    let clean_reply = Embedding::from_raw(vec![0.52, 0.12, 0.846]).unwrap();
    // 480 ms (< 600 ms) remote reply during clean local-mic floor overlap is recovered:
    assert_eq!(
        decide_unnamed_speaker_with_signals(
            (1_200, 1_680),
            &clean_reply,
            &bank,
            (&floor, &floor),
            UtteranceSignals {
                effective_dur_ms: 480,
                local_overlap_clean: local_idx.is_clean_local_overlap(1_200, 1_680),
                ..UtteranceSignals::default()
            },
        ),
        Some(p2)
    );
    // Under multi-remote conflict (holder: None, local_speaking: true), 480 ms safely abstains:
    assert_eq!(
        decide_unnamed_speaker_with_signals(
            (5_100, 5_580),
            &clean_reply,
            &bank,
            (&floor, &floor),
            UtteranceSignals {
                effective_dur_ms: 480,
                local_overlap_clean: local_idx.is_clean_local_overlap(5_100, 5_580),
                ..UtteranceSignals::default()
            },
        ),
        None
    );
}

#[test]
fn voicebank_v2_sub_centroids_anti_poisoning_and_padded_short_fbank() {
    let p2 = ParticipantKey::numbered(2);
    let p3 = ParticipantKey::numbered(3);

    // p2 speaks across 3 distinct registers (12 non-adjacent turns):
    // calm [0.82, 0.57, 0, 0], animated [0.82, -0.57, 0, 0], quiet [0.82, 0, 0.57, 0].
    // Global centroid points along [1, 0, 0, 0] (~0.82 cos), whereas k=3 sub-centroids
    // capture each register at ~0.999 cos with 1.00x weight!
    let modes = [
        [0.82_f32, 0.572, 0.0, 0.0],
        [0.82_f32, -0.572, 0.0, 0.0],
        [0.82_f32, 0.0, 0.572, 0.0],
    ];
    let mut p2_turns = Vec::new();
    for i in 0..12 {
        let m = modes[i % 3];
        let j = (i as f32) * 0.004;
        p2_turns.push((
            1_600,
            Embedding::from_raw(vec![m[0], m[1] + j, m[2], 0.01]).unwrap(),
        ));
    }
    // Inject one poisoned 6,000 ms impostor turn aligned with p3 [0, 0, 0, 1] into p3's twin check:
    let mut p3_turns: Vec<(u64, Embedding)> = (0..5)
        .map(|i| {
            (
                1_500,
                Embedding::from_raw(vec![0.0, 0.0, 0.02 * (i as f32), 1.0]).unwrap(),
            )
        })
        .collect();
    // Mis-ringed 6 s outlier from p2 inside p3's candidate list:
    p3_turns.push((
        6_000,
        Embedding::from_raw(vec![1.0, 0.0, 0.0, 0.0]).unwrap(),
    ));

    let mut candidates = HashMap::new();
    candidates.insert(p2, p2_turns);
    candidates.insert(p3, p3_turns);

    let bank = VoiceBank::from_candidates(&[p2, p3], &candidates);
    let prof_p2 = bank.profiles.iter().find(|p| p.key == p2).unwrap();
    let prof_p3 = bank.profiles.iter().find(|p| p.key == p3).unwrap();
    assert_eq!(prof_p2.sub_centroids.len(), 3);

    // Off-centroid register utterance scores > 0.99 (no 0.97x penalty, beating global ~0.82)!
    let animated_utt = Embedding::from_raw(vec![0.82, -0.572, 0.0, 0.0]).unwrap();
    assert!(bank.score(&animated_utt, p2).unwrap() > 0.99);

    // Anti-poisoning: the 6 s p2 outlier was weight-capped and evicted from p3's profile!
    assert_eq!(prof_p3.enrolled_turns, 5);
    assert!(
        prof_p3
            .centroid
            .cosine(&Embedding::from_raw(vec![1.0, 0.0, 0.0, 0.0]).unwrap())
            < 0.05
    );

    // Short-turn (< 0.60 s) voiced-only fbank extraction: 150 ms silence + 320 ms tone + 150 ms silence.
    // Standard CampPlus MIN_FRAMES=40 would either fail on 320 ms alone or suffer CMN shift from silence.
    let extractor = FbankExtractor::new();
    let mut short_clip = vec![0.0_f32; 2_400];
    short_clip.extend(
        (0..5_120).map(|i| 0.2 * (2.0 * std::f32::consts::PI * 240.0 * i as f32 / 16_000.0).sin()),
    );
    short_clip.extend(vec![0.0_f32; 2_400]);

    let (exp_s, exp_e, voiced_ms) =
        FbankExtractor::expand_voiced_span(&short_clip, 1_000, 1_200, 1_400);
    assert!(exp_s <= 1_160 && exp_e >= 1_450, "exp=({exp_s}, {exp_e})");
    assert!((290..=360).contains(&voiced_ms), "voiced_ms={voiced_ms}");

    let (v_frames, v_feats) = extractor.extract_voiced(&short_clip).unwrap();
    assert!((28..=35).contains(&v_frames), "v_frames={v_frames}");
    for b in 0..MEL_BINS {
        let mean: f32 = (0..v_frames)
            .map(|t| v_feats[t * MEL_BINS + b])
            .sum::<f32>()
            / v_frames as f32;
        assert!(mean.abs() < 1e-4);
    }

    // Sub-200 ms transient click (< 20 voiced frames) is rejected:
    let tiny_click: Vec<f32> = (0..2_000)
        .map(|i| 0.2 * (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 16_000.0).sin())
        .collect();
    assert!(extractor.extract_voiced(&tiny_click).is_none());
}

#[test]
fn holdout_multi_speaker_wnr_is_strictly_zero_across_twins_impostors_and_cocktails() {
    let dim = 192;
    let local = ParticipantKey::numbered(1);
    let enrolled_keys: Vec<ParticipantKey> = (2..=9).map(ParticipantKey::numbered).collect();
    let lurkers: Vec<ParticipantKey> = (10..=11).map(ParticipantKey::numbered).collect();
    let impostors: Vec<ParticipantKey> = (12..=13).map(ParticipantKey::numbered).collect();

    // True speaker voice bases (8 enrolled + 2 unenrolled impostors), including an
    // acoustic-twin pair (speakers 0 and 1 share ~0.52 cosine similarity).
    let mut bases: Vec<Embedding> = (0..8)
        .map(|i| synth_emb(dim, 1_000 + i as u64 * 37))
        .collect();
    bases[1] = mix_emb(&bases[0], 0.52, &bases[1], 0.854);
    let impostor_bases: Vec<Embedding> = (0..2)
        .map(|i| synth_emb(dim, 9_000 + i as u64 * 53))
        .collect();

    // Enroll each of the 8 speakers with 8 multi-register turns (two registers per speaker).
    let mut candidates = HashMap::new();
    let mut reg_shifts = Vec::new();
    for (idx, &k) in enrolled_keys.iter().enumerate() {
        let reg = synth_emb(dim, 5_000 + idx as u64 * 19);
        reg_shifts.push(reg.clone());
        let mut turns = Vec::new();
        for t in 0..8 {
            let mode = if t % 2 == 0 {
                mix_emb(&bases[idx], 0.88, &reg, 0.47)
            } else {
                mix_emb(&bases[idx], 0.88, &reg, -0.47)
            };
            let noise = synth_emb(dim, 20_000 + (idx * 100 + t) as u64);
            turns.push((1_600, mix_emb(&mode, 0.96, &noise, 0.28)));
        }
        candidates.insert(k, turns);
    }

    let mut evidence = vec![Evidence::Participant(Participant {
        at_ms: 0,
        key: local,
        name: SpeakerName::parse("Host"),
        is_local: true,
    })];
    let mut all_remote = Vec::new();
    for (i, &k) in enrolled_keys
        .iter()
        .chain(&lurkers)
        .chain(&impostors)
        .enumerate()
    {
        all_remote.push(k);
        evidence.push(Evidence::Participant(Participant {
            at_ms: 0,
            key: k,
            name: SpeakerName::parse(&format!("Peer {}", i + 1)),
            is_local: false,
        }));
    }
    // Enrolled speakers light rings early; silent lurkers never light; impostor[0] lights at 5 s.
    evidence.push(Evidence::Floor {
        at_ms: 5_000,
        holder: Some(impostors[0]),
        local_speaking: false,
        took_ms: 4,
    });
    for step in 0..=40 {
        let at_ms = 60_000 + step * 500;
        let holder = if step < 10 {
            Some(enrolled_keys[0])
        } else if step < 20 {
            Some(local)
        } else {
            None
        };
        evidence.push(Evidence::Floor {
            at_ms,
            holder,
            local_speaking: (10..20).contains(&step),
            took_ms: 4,
        });
    }

    let roster = Roster::of(&evidence);
    let seen = Floor::seen(&evidence, &roster);
    let heard = seen.heard(500, 1_000);
    let raw_heard = seen.heard(500, 0);
    let bank = VoiceBank::from_candidates_with_evidence(&all_remote, &candidates, &evidence);

    let mut total_clean_trials = 0usize;
    let mut named_correct = 0usize;
    let mut wrong_names = 0usize;

    // 1. Held-out clean turns across all 8 speakers x 3 regimes (ring, local-overlap, zero-ring).
    for (idx, &true_key) in enrolled_keys.iter().enumerate() {
        for trial in 0..15 {
            let mode = if trial % 2 == 0 {
                mix_emb(&bases[idx], 0.88, &reg_shifts[idx], 0.47)
            } else {
                mix_emb(&bases[idx], 0.88, &reg_shifts[idx], -0.47)
            };
            // Realistic real-world noisy utterance embedding (target cos ~0.55..0.75).
            let ch_noise = synth_emb(dim, 50_000 + (idx * 100 + trial) as u64);
            let utt = mix_emb(&mode, 0.68, &ch_noise, 0.73);

            let (span, local_clean) = if idx == 0 && trial < 5 {
                // Active ring on speaker 0
                ((61_000, 61_900), false)
            } else if trial % 3 == 0 {
                // Local-mic floor overlap (480 ms .. 1_400 ms)
                let dur = if trial % 6 == 0 { 500 } else { 1_100 };
                ((66_000, 66_000 + dur), true)
            } else {
                // Neutral zero-ring (1_000 ms .. 1_900 ms)
                ((72_000, 73_300), false)
            };

            total_clean_trials += 1;
            let got = decide_unnamed_speaker_with_signals(
                span,
                &utt,
                &bank,
                (&heard, &raw_heard),
                UtteranceSignals {
                    effective_dur_ms: span.1 - span.0,
                    local_overlap_clean: local_clean,
                    ..UtteranceSignals::default()
                },
            );
            match got {
                Some(k) if k == true_key => named_correct += 1,
                Some(_) => wrong_names += 1,
                None => {}
            }
        }
    }

    // 2. Adversarial two-speaker cocktails (alpha in 0.35..=0.65): must NEVER guess wrong or split-guess!
    for a in 0..8 {
        for b in (a + 1)..8 {
            for w in [0.40_f32, 0.50, 0.60] {
                let mix = mix_emb(&bases[a], w, &bases[b], 1.0 - w);
                let got = decide_unnamed_speaker(
                    (72_000, 73_600),
                    &mix,
                    &bank,
                    (&heard, &raw_heard),
                    None,
                );
                if got.is_some() {
                    wrong_names += 1;
                }
            }
        }
    }

    // 3. Adversarial unenrolled impostor turns (both near t=5s active window and at t=72s):
    // True speaker is NOT in VoiceBank, so ANY returned Some(_) is a wrong name!
    for (imp_idx, imp_base) in impostor_bases.iter().enumerate() {
        for trial in 0..20 {
            let noise = synth_emb(dim, 80_000 + (imp_idx * 100 + trial) as u64);
            let utt = mix_emb(imp_base, 0.85, &noise, 0.52);
            for span in [(10_000_u64, 11_800_u64), (66_000, 67_500), (72_000, 73_800)] {
                if decide_unnamed_speaker_with_signals(
                    span,
                    &utt,
                    &bank,
                    (&heard, &raw_heard),
                    UtteranceSignals {
                        effective_dur_ms: span.1 - span.0,
                        local_overlap_clean: span.0 == 66_000,
                        ..UtteranceSignals::default()
                    },
                )
                .is_some()
                {
                    wrong_names += 1;
                }
            }
        }
    }

    assert_eq!(wrong_names, 0, "holdout WNR must be strictly 0.00%");
    assert!(
        named_correct * 100 >= total_clean_trials * 95,
        "expected >=95% synthetic clean recall, got {named_correct}/{total_clean_trials}"
    );
}

#[test]
fn merge_voice_attributions_preserves_phase1_and_user_corrections() {
    let p2 = ParticipantKey::numbered(2);
    let p3 = ParticipantKey::numbered(3);
    let base = vec![
        Attribution {
            span: Interval::new(0, 1_500),
            said: Said::By(p2, Why::HeldFloor),
        },
        Attribution {
            span: Interval::new(2_000, 3_500),
            said: Said::ByNobody(WhyNot::NobodyHeldFloor),
        },
        Attribution {
            span: Interval::new(4_000, 5_000),
            said: Said::ByNobody(WhyNot::Corrected),
        },
    ];
    let added = vec![
        (Interval::new(2_100, 3_200), Said::By(p3, Why::HeldFloor)),
        (Interval::new(4_000, 5_000), Said::By(p3, Why::HeldFloor)),
    ];
    let merged = merge_voice_attributions(&[], &base, &added);
    assert!(
        merged
            .iter()
            .any(|a| a.span == Interval::new(0, 1_500) && a.said == Said::By(p2, Why::HeldFloor))
    );
    assert!(
        merged.iter().any(
            |a| a.span == Interval::new(2_100, 3_200) && a.said == Said::By(p3, Why::HeldFloor)
        )
    );
    assert!(
        merged.iter().any(|a| a.span == Interval::new(4_000, 5_000)
            && a.said == Said::ByNobody(WhyNot::Corrected))
    );
}

fn reference_merge_voice_attributions(
    base_attributions: &[Attribution],
    added: &[(Interval, Said)],
) -> Vec<Attribution> {
    let mut current = base_attributions.to_vec();
    for &(span, voice_said) in added {
        let (s_start, s_end) = (span.start_ms(), span.end_ms());
        let mut next = Vec::with_capacity(current.len() + 2);
        for attr in current {
            let (a_start, a_end) = (attr.span.start_ms(), attr.span.end_ms());
            if a_end <= s_start || a_start >= s_end {
                next.push(attr);
                continue;
            }
            if matches!(attr.said, Said::By(..) | Said::ByNobody(WhyNot::Corrected)) {
                next.push(attr);
                continue;
            }
            if a_start < s_start {
                next.push(Attribution {
                    span: Interval::new(a_start, s_start),
                    said: attr.said,
                });
            }
            if a_end > s_end {
                next.push(Attribution {
                    span: Interval::new(s_end, a_end),
                    said: attr.said,
                });
            }
        }
        next.push(Attribution {
            span,
            said: voice_said,
        });
        next.sort_by_key(|a| (a.span.start_ms(), a.span.end_ms()));
        current = next;
    }
    let mut merged: Vec<Attribution> = Vec::new();
    for attr in current {
        match merged.last_mut() {
            Some(last)
                if last.said == attr.said
                    && attr.span.start_ms() < last.span.end_ms() + CONTINUOUS_GAP_MS =>
            {
                last.span = Interval::new(
                    last.span.start_ms(),
                    last.span.end_ms().max(attr.span.end_ms()),
                );
            }
            _ => merged.push(attr),
        }
    }
    merged
}

#[test]
fn merge_voice_attributions_matches_reference_across_randomized_and_4h_spans() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next_u64 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    for trial in 0..80_usize {
        let base_len = 1 + (next_u64() as usize % 60);
        let mut cursor = 0_u64;
        let mut base = Vec::with_capacity(base_len);
        for _ in 0..base_len {
            let start = cursor + (next_u64() % 450);
            let dur = 50 + (next_u64() % 2_400);
            let said = match next_u64() % 6 {
                0 => Said::By(ParticipantKey::numbered(2), Why::HeldFloor),
                1 => Said::By(ParticipantKey::numbered(3), Why::Corrected),
                2 => Said::ByNobody(WhyNot::Corrected),
                3 => Said::ByNobody(WhyNot::NobodyHeldFloor),
                4 => Said::ByNobody(WhyNot::FloorChanged),
                _ => Said::ByNobody(WhyNot::Mixed),
            };
            base.push(Attribution {
                span: Interval::new(start, start + dur),
                said,
            });
            cursor = start + dur;
        }
        if trial % 4 == 0 {
            base.reverse();
        }
        let max_t = cursor.max(1_000);
        let added_len = (next_u64() as usize) % 45;
        let mut added = Vec::with_capacity(added_len);
        for _ in 0..added_len {
            let start = next_u64() % max_t;
            let dur = 1 + (next_u64() % 1_800);
            let who = ParticipantKey::numbered(2 + (next_u64() % 3) as u32);
            added.push((
                Interval::new(start, start + dur),
                Said::By(who, Why::HeldFloor),
            ));
        }
        let expected = reference_merge_voice_attributions(&base, &added);
        let actual = merge_voice_attributions(&[], &base, &added);
        assert_eq!(actual, expected, "mismatch on trial {trial}");
    }

    // 4-hour scale check: 6,000 base attributions + 1,000 voiceprint spans.
    let mut base_4h = Vec::with_capacity(6_000);
    let mut added_4h = Vec::with_capacity(1_000);
    for i in 0..6_000_u64 {
        let s = i * 2_400;
        let said = if i % 6 == 1 {
            Said::ByNobody(WhyNot::NobodyHeldFloor)
        } else {
            Said::By(ParticipantKey::numbered(2 + (i % 2) as u32), Why::HeldFloor)
        };
        base_4h.push(Attribution {
            span: Interval::new(s, s + 1_900),
            said,
        });
        if i % 6 == 1 {
            added_4h.push((
                Interval::new(s + 100, s + 1_750),
                Said::By(
                    ParticipantKey::numbered(2 + ((i / 6) % 2) as u32),
                    Why::HeldFloor,
                ),
            ));
        }
    }
    let expected_4h = reference_merge_voice_attributions(&base_4h, &added_4h);
    let started = std::time::Instant::now();
    let actual_4h = merge_voice_attributions(&[], &base_4h, &added_4h);
    let elapsed_ms = started.elapsed().as_secs_f64() * 1_000.0;
    assert_eq!(actual_4h, expected_4h);
    assert!(
        elapsed_ms < 50.0,
        "6,000-turn merge_voice_attributions took {elapsed_ms:.2} ms"
    );
}

#[test]
fn missing_model_or_wav_falls_back_cleanly_and_writes_zero_files() {
    let dir = std::env::temp_dir().join(format!("hex-vp-fallback-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let entries = vec![TranscriptEntry::new(
        MeetingSource::System,
        1_000,
        2_500,
        "Testing graceful fallback.",
    )];
    let attrs = vec![Attribution {
        span: Interval::new(1_000, 2_500),
        said: Said::ByNobody(WhyNot::NobodyHeldFloor),
    }];
    let mut cache = SessionVoiceCache::default();
    let (out_e, out_a) = refine_with_voiceprints(
        (&dir, &dir.join("missing.onnx")),
        entries.clone(),
        &[],
        attrs.clone(),
        &[],
        Calibration::Unproven,
        &mut cache,
    );
    assert_eq!(out_e, entries);
    assert_eq!(out_a, attrs);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn four_hour_rolling_chunk_with_thousand_voiceprints_stays_under_five_milliseconds() {
    use super::super::Speakers;
    use super::super::names::name_lines_prepared;
    use super::super::prepared::PreparedEvidence;

    let evidence = vec![
        Evidence::Participant(Participant {
            key: ParticipantKey::numbered(1),
            name: SpeakerName::parse("Local"),
            is_local: true,
            at_ms: 0,
        }),
        Evidence::Participant(Participant {
            key: ParticipantKey::numbered(2),
            name: SpeakerName::parse("Priya"),
            is_local: false,
            at_ms: 0,
        }),
        Evidence::Participant(Participant {
            key: ParticipantKey::numbered(3),
            name: SpeakerName::parse("Marcus"),
            is_local: false,
            at_ms: 0,
        }),
    ];
    let prepared_before = PreparedEvidence::from_slice(&evidence);
    let prepared_after = PreparedEvidence::from_slice(&evidence);

    // Build the 4-hour (`6,000`-turn, `4,500`-System, `1,000`-voiceprint) attribution state.
    let mut base_init = Vec::with_capacity(4_510);
    let mut added_init = Vec::with_capacity(1_010);
    let mut sys_seen = 0_usize;
    for turn in 0..6_000_u64 {
        if turn % 4 == 3 {
            continue;
        }
        let s = turn * 2_400 + 150;
        let e = s + 1_850;
        // Exactly 1,000 of the 4,500 remote turns (`sys_seen < 4_000 && sys_seen % 4 == 1`)
        // are unnamed by Phase 1 and resolved by voiceprints.
        if sys_seen < 4_000 && sys_seen % 4 == 1 {
            base_init.push(Attribution {
                span: Interval::new(s, e),
                said: Said::ByNobody(WhyNot::NobodyHeldFloor),
            });
            let who = ParticipantKey::numbered(if (sys_seen / 4).is_multiple_of(2) {
                2
            } else {
                3
            });
            added_init.push((Interval::new(s, e), Said::By(who, Why::HeldFloor)));
        } else {
            let who = ParticipantKey::numbered(if sys_seen.is_multiple_of(2) { 2 } else { 3 });
            base_init.push(Attribution {
                span: Interval::new(s, e),
                said: Said::By(who, Why::HeldFloor),
            });
        }
        sys_seen += 1;
    }
    assert_eq!(base_init.len(), 4_500);
    assert_eq!(added_init.len(), 1_000);

    let mut base_before = base_init.clone();
    let mut added_before = added_init.clone();
    let mut known_before = Speakers::default();

    let mut base_after = base_init;
    let mut added_after = added_init;
    let mut known_after = Speakers::default();

    let extend_tail = |entries: &[TranscriptEntry],
                       base: &mut Vec<Attribution>,
                       added: &mut Vec<(Interval, Said)>| {
        if let Some(last) = entries
            .iter()
            .rev()
            .find(|e| e.source == MeetingSource::System)
            && base
                .last()
                .is_none_or(|b| b.span.start_ms() < last.start_ms)
        {
            base.push(Attribution {
                span: Interval::new(last.start_ms, last.end_ms),
                said: Said::ByNobody(WhyNot::NobodyHeldFloor),
            });
            let who = ParticipantKey::numbered(if added.len().is_multiple_of(2) { 2 } else { 3 });
            added.push((
                Interval::new(last.start_ms, last.end_ms),
                Said::By(who, Why::HeldFloor),
            ));
        }
    };

    let (before_ms, after_ms) = crate::meeting::transcript::bench_four_hour_rolling_with_namer(
        move |_, entries, _| {
            extend_tail(&entries, &mut base_before, &mut added_before);
            let merged = reference_merge_voice_attributions(&base_before, &added_before);
            name_lines_prepared(&entries, &merged, &prepared_before)
                .keeping_ids(&mut known_before)
                .entries
        },
        move |_, entries, _| {
            extend_tail(&entries, &mut base_after, &mut added_after);
            let merged = merge_voice_attributions(&entries, &base_after, &added_after);
            name_lines_prepared(&entries, &merged, &prepared_after)
                .keeping_ids(&mut known_after)
                .entries
        },
    );

    eprintln!(
        "4h rolling benchmark (6,000 turns, 1,000 voiceprints): before={before_ms:.2} ms/chunk, after={after_ms:.2} ms/chunk"
    );
    assert!(
        after_ms < before_ms * 0.10,
        "expected >10x speedup at hour 4, got before={before_ms:.2} ms, after={after_ms:.2} ms"
    );
    let budget_ms = if cfg!(debug_assertions) { 60.0 } else { 5.0 };
    assert!(
        after_ms < budget_ms,
        "hour-4 rolling chunk exceeded {budget_ms:.1} ms budget: {after_ms:.2} ms"
    );
}
