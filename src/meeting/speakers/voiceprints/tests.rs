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
    decide_sandwich_speaker, decide_unnamed_speaker, decide_unnamed_speaker_with_signals,
    dominant_floor_holder, merge_voice_attributions, refine_with_voiceprints,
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
                _ => Said::ByNobody(WhyNot::FloorChanged),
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
    let (base_4h, added_4h) = four_hour_voiceprint_spans();
    let expected_4h = reference_merge_voice_attributions(&base_4h, &added_4h);
    assert_eq!(
        merge_voice_attributions(&[], &base_4h, &added_4h),
        expected_4h
    );
}

/// 6,000 base attributions (every sixth unnamed) and 1,000 voiceprint spans
/// resolving the unnamed ones: the attribution state at hour 4 of a meeting.
fn four_hour_voiceprint_spans() -> (Vec<Attribution>, Vec<(Interval, Said)>) {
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
    (base_4h, added_4h)
}

// Wall-clock budgets depend on the machine, so they stay out of the default
// suite (and the Nix package build); run them with `--run-ignored only`.
#[test]
#[ignore = "timing benchmark; run on a quiet machine"]
fn four_hour_merge_voice_attributions_stays_under_fifty_milliseconds() {
    let (base_4h, added_4h) = four_hour_voiceprint_spans();
    let started = std::time::Instant::now();
    let actual_4h = merge_voice_attributions(&[], &base_4h, &added_4h);
    let elapsed_ms = started.elapsed().as_secs_f64() * 1_000.0;
    assert!(!actual_4h.is_empty());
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

/// Streams three hour-4 chunks through the rolling worker with 6,000 turns and
/// 1,000 voiceprints, checking each snapshot matches the reference path bit for
/// bit, and returns the mean (reference, incremental) milliseconds per chunk.
fn four_hour_rolling_with_thousand_voiceprints() -> (f64, f64) {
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

    (before_ms, after_ms)
}

#[test]
fn four_hour_rolling_chunk_with_thousand_voiceprints_matches_reference() {
    four_hour_rolling_with_thousand_voiceprints();
}

#[test]
#[ignore = "timing benchmark; run on a quiet machine"]
fn four_hour_rolling_chunk_with_thousand_voiceprints_stays_under_five_milliseconds() {
    let (before_ms, after_ms) = four_hour_rolling_with_thousand_voiceprints();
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

fn write_test_embedder_onnx(path: &std::path::Path) {
    let enc = |tag: u8, payload: &[u8], out: &mut Vec<u8>| {
        out.push(tag);
        let mut len = payload.len();
        while len >= 0x80 {
            out.push((len as u8) | 0x80);
            len >>= 7;
        }
        out.push(len as u8);
        out.extend_from_slice(payload);
    };
    let mut tp = Vec::new();
    enc(0x0a, &[0x08, 0x01], &mut tp);
    let vi = |name: &[u8]| {
        let mut v = Vec::new();
        enc(0x0a, name, &mut v);
        enc(0x12, &tp, &mut v);
        v
    };
    let mut abs_n = Vec::new();
    enc(0x0a, b"x", &mut abs_n);
    enc(0x12, b"a", &mut abs_n);
    enc(0x22, b"Abs", &mut abs_n);

    let mut axes = Vec::new();
    enc(0x0a, b"axes", &mut axes);
    axes.extend_from_slice(&[0x40, 0x01, 0xa0, 0x01, 0x07]);
    let mut keep = Vec::new();
    enc(0x0a, b"keepdims", &mut keep);
    keep.extend_from_slice(&[0x18, 0x00, 0xa0, 0x01, 0x02]);
    let mut red_n = Vec::new();
    enc(0x0a, b"a", &mut red_n);
    enc(0x12, b"y", &mut red_n);
    enc(0x22, b"ReduceMean", &mut red_n);
    enc(0x2a, &axes, &mut red_n);
    enc(0x2a, &keep, &mut red_n);

    let mut graph = Vec::new();
    enc(0x0a, &abs_n, &mut graph);
    enc(0x0a, &red_n, &mut graph);
    enc(0x12, b"test_embedder", &mut graph);
    enc(0x5a, &vi(b"x"), &mut graph);
    enc(0x62, &vi(b"y"), &mut graph);

    let mut model = vec![0x08, 0x06];
    enc(0x3a, &graph, &mut model);
    enc(0x42, &[0x10, 11], &mut model);
    fs::write(path, model).unwrap();
}

/// Writes a 16 kHz mono float32 WAV where each `(start_ms, end_ms, profile, gain)`
/// span adds an orthogonal FM-swept voice signature (`profile`: `2` = low band,
/// `3` = high band, `4` = mid band, `9` = ultra-high band). Overlapping spans mix
/// additively so simultaneous speech exercises genuine acoustic crosstalk.
fn write_mixed_fm_wav(path: &std::path::Path, total_ms: u64, spans: &[(u64, u64, u32, f32)]) {
    let total_samples = (total_ms as usize) * 16;
    let mut pcm = vec![0.0_f32; total_samples];
    for &(start_ms, end_ms, who, gain) in spans {
        let s_idx = (start_ms as usize * 16).min(total_samples);
        let e_idx = (end_ms as usize * 16).min(total_samples);
        let (center_hz, swing_hz, mod_hz) = match who {
            2 => (230.0_f32, 75.0_f32, 5.5_f32),
            3 => (2_300.0_f32, 550.0_f32, 6.5_f32),
            4 => (780.0_f32, 210.0_f32, 6.0_f32),
            _ => (3_600.0_f32, 260.0_f32, 7.2_f32),
        };
        let len = e_idx.saturating_sub(s_idx);
        let ramp = 240_usize.min(len / 4).max(1);
        let mut phase = 0.0_f32;
        for (k, slot) in pcm[s_idx..e_idx].iter_mut().enumerate() {
            let t = k as f32 / 16_000.0;
            let inst_hz = center_hz + swing_hz * (2.0 * std::f32::consts::PI * mod_hz * t).sin();
            phase += 2.0 * std::f32::consts::PI * inst_hz / 16_000.0;
            let env = (k.min(len - 1 - k).min(ramp) as f32) / (ramp as f32);
            let harm = if who >= 9 {
                0.0
            } else {
                0.09 * (2.0 * phase).sin()
            };
            *slot += gain * env * (0.24 * phase.sin() + harm);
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

#[test]
fn dominant_floor_87pct_with_700ms_blip_recovers_on_cam_agreement_and_abstains_on_disagreement_or_crosstalk()
 {
    let p1 = ParticipantKey::numbered(1);
    let p2 = ParticipantKey::numbered(2);
    let p3 = ParticipantKey::numbered(3);
    let p4 = ParticipantKey::numbered(4);

    let mut candidates = HashMap::new();
    for (k, v) in [
        (p2, [1.0_f32, 0.0, 0.0, 0.0]),
        (p3, [0.0_f32, 1.0, 0.0, 0.0]),
        (p4, [0.0_f32, 0.0, 1.0, 0.0]),
    ] {
        // 2 turns each (`sparse_penalty = 0.06` active) so previous Step 1 (`min_cos >= 0.42`,
        // `z_1 >= 1.55`, `ring_speakers.len() <= 2`) rejected moderate-SNR dominant turns.
        candidates.insert(
            k,
            vec![
                (
                    1_600,
                    Embedding::from_raw(vec![v[0], v[1], v[2], 0.02]).unwrap(),
                ),
                (
                    1_600,
                    Embedding::from_raw(vec![v[0], v[1], v[2], -0.02]).unwrap(),
                ),
            ],
        );
    }

    // 5,400 ms turn `[1_000, 6_400]` at 100 ms leaf polling (lag = 500 ms, release_tail = 1,000 ms):
    // p2 holds 4,700 ms (87.04% >= 82%) and p3 blips for 700 ms (0.7 s < 1.0 s) at 3_500..4_200 ms.
    let mut ev = vec![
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
    for step in 0..=80_u64 {
        let at_ms = step * 100;
        let holder = if (4_000..4_700).contains(&at_ms) {
            Some(p3)
        } else if (1_500..=7_400).contains(&at_ms) {
            Some(p2)
        } else {
            None
        };
        ev.push(Evidence::Floor {
            at_ms,
            holder,
            local_speaking: false,
            took_ms: 4,
        });
    }
    let bank = VoiceBank::from_candidates_with_evidence(&[p2, p3, p4], &candidates, &ev);
    let roster = Roster::of(&ev);
    let seen = Floor::seen(&ev, &roster);
    let heard = seen.heard(500, 500);
    let raw_heard = seen.heard(500, 0);

    // Phase 1 leaves `[1_000, 6_400]` unnamed (`Them`) due to `SteadyWindow` `FloorChanged`.
    let turn = TranscriptEntry::new(
        MeetingSource::System,
        1_000,
        6_400,
        "Walking through the rollout timeline for next week.",
    );
    let (p1_entries, p1_attrs) = super::super::handoff::resolve_entries(
        std::slice::from_ref(&turn),
        &[],
        &ev,
        Calibration::Unproven,
    );
    let p1_named = super::super::names::name_lines(&p1_entries, &p1_attrs, &ev);
    assert!(p1_named.entries[0].speaker.is_none());

    // Exact 87.0% dominant holder + 700 ms minority blip recognized.
    assert_eq!(
        dominant_floor_holder((1_000, 6_400), (&heard, &raw_heard)),
        Some((p2, 700))
    );

    // 1. CAM++ agrees with dominant speaker p2 (even at moderate cos ~0.38, sparse bank): recovered!
    let p2_voice = Embedding::from_raw(vec![0.38, 0.05, 0.04, 0.923]).unwrap();
    assert_eq!(
        decide_unnamed_speaker((1_000, 6_400), &p2_voice, &bank, (&heard, &raw_heard), None),
        Some(p2)
    );

    // 2. CAM++ disagrees (voice matches blipping speaker p3 or third speaker p4): stays `Them` (`None`)!
    let p3_voice = Embedding::from_raw(vec![0.05, 0.72, 0.02, 0.692]).unwrap();
    let p4_voice = Embedding::from_raw(vec![0.04, 0.03, 0.75, 0.659]).unwrap();
    assert_eq!(
        decide_unnamed_speaker((1_000, 6_400), &p3_voice, &bank, (&heard, &raw_heard), None),
        None
    );
    assert_eq!(
        decide_unnamed_speaker((1_000, 6_400), &p4_voice, &bank, (&heard, &raw_heard), None),
        None
    );

    // 3. Crosstalk (both equal-energy cocktail and lower-SNR simultaneous p2+p3 speech): stays `Them`!
    let equal_cocktail = Embedding::from_raw(vec![0.62, 0.56, 0.0, 0.549]).unwrap();
    let noisy_crosstalk = Embedding::from_raw(vec![0.41, 0.35, 0.0, 0.842]).unwrap();
    assert_eq!(
        decide_unnamed_speaker(
            (1_000, 6_400),
            &equal_cocktail,
            &bank,
            (&heard, &raw_heard),
            None,
        ),
        None
    );
    assert_eq!(
        decide_unnamed_speaker(
            (1_000, 6_400),
            &noisy_crosstalk,
            &bank,
            (&heard, &raw_heard),
            None,
        ),
        None
    );

    // 4. Uncapped `ring_speakers` (`len == 3`): p2 holds 86.7% of a 6,000 ms turn while p3 (400 ms)
    // and p4 (400 ms) both blip (`800 ms < 1,000 ms` total) -> recovered when CAM++ agrees with p2!
    let mut ev_three = ev[..4].to_vec();
    for step in 0..=80_u64 {
        let at_ms = step * 100;
        let holder = if (3_000..3_400).contains(&at_ms) {
            Some(p3)
        } else if (5_000..5_400).contains(&at_ms) {
            Some(p4)
        } else if (1_500..=7_900).contains(&at_ms) {
            Some(p2)
        } else {
            None
        };
        ev_three.push(Evidence::Floor {
            at_ms,
            holder,
            local_speaking: false,
            took_ms: 4,
        });
    }
    let seen_three = Floor::seen(&ev_three, &roster);
    let heard_three = seen_three.heard(500, 500);
    let raw_three = seen_three.heard(500, 0);
    assert_eq!(
        dominant_floor_holder((1_000, 7_000), (&heard_three, &raw_three)),
        Some((p2, 800))
    );
    assert_eq!(
        decide_unnamed_speaker(
            (1_000, 7_000),
            &p2_voice,
            &bank,
            (&heard_three, &raw_three),
            None,
        ),
        Some(p2)
    );

    // 5. Minority hold >= 1.0 s (`1,100 ms` of p3) is NOT treated as a blip.
    let mut ev_long_b = ev[..4].to_vec();
    for step in 0..=85_u64 {
        let at_ms = step * 100;
        let holder = if (3_500..4_600).contains(&at_ms) {
            Some(p3)
        } else if (1_500..=8_000).contains(&at_ms) {
            Some(p2)
        } else {
            None
        };
        ev_long_b.push(Evidence::Floor {
            at_ms,
            holder,
            local_speaking: false,
            took_ms: 4,
        });
    }
    let seen_long = Floor::seen(&ev_long_b, &roster);
    assert_eq!(
        dominant_floor_holder(
            (1_000, 7_500),
            (&seen_long.heard(500, 500), &seen_long.heard(500, 0))
        ),
        None
    );
}

#[test]
fn central_3s_core_enrolls_speaker_on_4s_plus_dominant_turns_with_edge_spillovers() {
    use crate::meeting::Labels;
    use crate::meeting::speakers::handoff::resolve_entries;
    use crate::meeting::speakers::names::name_lines;

    let dir = std::env::temp_dir().join(format!("hex-vp-core-enroll-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let onnx = dir.join("synth.onnx");
    write_test_embedder_onnx(&onnx);

    let p1 = ParticipantKey::numbered(1);
    let p2 = ParticipantKey::numbered(2);
    let p3 = ParticipantKey::numbered(3);

    // p2 ("River") NEVER gets a pure zero-blip turn: both of River's >= 4.0 s dominant turns
    // (`[1_000, 5_500]` = 4.5 s and `[14_000, 19_000]` = 5.0 s) have `400 ms` edge spillovers
    // from p3 ("Sage") in both floor polls and WAV audio at the turn edges, while their central
    // 3.0 s cores (`[1_750, 4_750]` and `[15_000, 18_000]`) are pure River.
    let wav_spans = vec![
        // Turn 0 (`1_000..5_500`): Sage spills `1_000..1_400`, River speaks `1_400..5_500`.
        (1_000_u64, 1_400_u64, 3_u32, 1.0_f32),
        (1_400, 5_500, 2, 1.0),
        // Turn 1 (`8_000..10_200`): clean solo Sage turn.
        (8_000, 10_200, 3, 1.0),
        // Turn 2 (`14_000..19_000`): River speaks `14_000..18_600`, Sage spills `18_600..19_000`.
        (14_000, 18_600, 2, 1.0),
        (18_600, 19_000, 3, 1.0),
        // Turn 3 (`22_000..24_200`): clean solo Sage turn.
        (22_000, 24_200, 3, 1.0),
        // Turn 4 (`28_000..29_500`): zero-ring unlit River turn (`1.5 s`) requiring River's VoiceBank!
        (28_000, 29_500, 2, 1.0),
    ];
    write_mixed_fm_wav(&dir.join("system.wav"), 36_000, &wav_spans);

    let entries = vec![
        TranscriptEntry::new(
            MeetingSource::System,
            1_000,
            5_500,
            "First long dominant turn with leading edge spillover.",
        ),
        TranscriptEntry::new(MeetingSource::System, 8_000, 10_200, "Clean solo reply."),
        TranscriptEntry::new(
            MeetingSource::System,
            14_000,
            19_000,
            "Second long dominant turn with trailing edge spillover.",
        ),
        TranscriptEntry::new(MeetingSource::System, 22_000, 24_200, "Second clean reply."),
        TranscriptEntry::new(
            MeetingSource::System,
            28_000,
            29_500,
            "Unlit follow-up from River.",
        ),
    ];

    let mut ev = vec![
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
    ];
    for step in 0..=350_u64 {
        let at_ms = step * 100;
        // Shift by +500 ms lag (`Timing::default()` has onset_lag = 500, release_tail = 1,000 -> trim = 500).
        let holder = if (1_500..1_900).contains(&at_ms)
            || (8_500..=11_200).contains(&at_ms)
            || (19_100..19_500).contains(&at_ms)
            || (22_500..=25_200).contains(&at_ms)
        {
            Some(p3)
        } else if (1_900..=6_500).contains(&at_ms) || (14_500..19_100).contains(&at_ms) {
            Some(p2)
        } else {
            None
        };
        ev.push(Evidence::Floor {
            at_ms,
            holder,
            local_speaking: false,
            took_ms: 4,
        });
    }

    // Phase 1 names 0 of River's 3 turns (edge spillovers mark Turns 0 and 2 `FloorChanged`,
    // and Turn 4 has `Nobody` on the floor).
    let (p1_entries, p1_attrs) = resolve_entries(&entries, &[], &ev, Calibration::Unproven);
    let p1_named = name_lines(&p1_entries, &p1_attrs, &ev);
    let p1_labels: Vec<&str> = p1_named
        .entries
        .iter()
        .map(|e| Labels::by_track(&p1_named.speakers).of(e).as_str())
        .collect();
    assert_eq!(p1_labels, ["Them", "Sage", "Them", "Sage", "Them"]);

    // Phase 2 enrolls River from the central 3.0 s cores and recovers all 3 of River's turns!
    let mut cache = SessionVoiceCache::default();
    let (vp_entries, vp_attrs) = refine_with_voiceprints(
        (&dir, &onnx),
        p1_entries,
        &[],
        p1_attrs,
        &ev,
        Calibration::Unproven,
        &mut cache,
    );
    let final_named = name_lines(&vp_entries, &vp_attrs, &ev);
    let final_labels: Vec<&str> = final_named
        .entries
        .iter()
        .map(|e| Labels::by_track(&final_named.speakers).of(e).as_str())
        .collect();
    assert_eq!(final_labels, ["River", "Sage", "River", "Sage", "River"]);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn acoustic_sandwich_bridge_recovers_confirmed_same_speaker_gap_and_blocks_interjections() {
    use crate::meeting::Labels;
    use crate::meeting::speakers::handoff::resolve_entries;
    use crate::meeting::speakers::names::name_lines;

    let dir = std::env::temp_dir().join(format!("hex-vp-sandwich-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let onnx = dir.join("synth.onnx");
    write_test_embedder_onnx(&onnx);

    let p1 = ParticipantKey::numbered(1);
    let p2 = ParticipantKey::numbered(2);
    let p3 = ParticipantKey::numbered(3);

    // Enroll River (`p2`, profile 2) and Sage (`p3`, profile 3) on clean solo turns, then test:
    // 1. Confirmed sandwich (`River -> 1.1 s moderate-SNR River (cos ~0.41) -> River`):
    //    blind zero-ring abstains (`cos < 0.45`), acoustic sandwich confirms River -> `"River"`!
    // 2. Non-sandwiched control (`Sage -> same 1.1 s moderate-SNR River -> River`):
    //    not sandwiched by the same speaker, so blind zero-ring keeps `"Them"`!
    // 3. Contradicted sandwich (`River -> 1.1 s Sage interjection "Yeah" -> River`):
    //    CAM++ ranks Sage != River -> MUST stay `"Them"` (zero wrong names)!
    // 4. Crosstalk sandwich (`River -> 1.1 s simultaneous River + Sage -> River`):
    //    cocktail detector vetoes -> MUST stay `"Them"`!
    let wav_spans = vec![
        // Clean solo enrollments (`4` turns each):
        (1_000_u64, 3_000_u64, 2_u32, 1.0_f32),
        (4_000, 6_000, 3, 1.0),
        (7_000, 9_000, 2, 1.0),
        (10_000, 12_000, 3, 1.0),
        (13_000, 15_000, 2, 1.0),
        (16_000, 18_000, 3, 1.0),
        (19_000, 21_000, 2, 1.0),
        (22_000, 24_000, 3, 1.0),
        // Case 1 (`26_000..33_500`): River -> 500 ms unlit River (`29_300..29_800`) -> River
        // (`dur = 500 ms < MIN_ZERO_RING_TURN_MS`, so blind zero-ring abstains without sandwich!)
        (26_000, 28_800, 2, 1.0),
        (29_300, 29_800, 2, 1.0),
        (30_900, 33_500, 2, 1.0),
        // Case 2 (`36_000..43_500`): Sage -> same 500 ms unlit River (`39_300..39_800`) -> River
        (36_000, 38_800, 3, 1.0),
        (39_300, 39_800, 2, 1.0),
        (40_900, 43_500, 2, 1.0),
        // Case 3 (`46_000..53_500`): River -> 500 ms Sage interjection (`49_300..49_800`) -> River
        // (CAM++ ranks Sage != River, so sandwich NEVER blindly bridges to River!)
        (46_000, 48_800, 2, 1.0),
        (49_300, 49_800, 3, 1.0),
        (50_900, 53_500, 2, 1.0),
        // Case 4 (`56_000..63_500`): River -> simultaneous River + Sage crosstalk -> River
        (56_000, 58_800, 2, 1.0),
        (59_300, 60_400, 2, 1.0),
        (59_300, 60_400, 3, 1.0),
        (60_900, 63_500, 2, 1.0),
    ];
    write_mixed_fm_wav(&dir.join("system.wav"), 70_000, &wav_spans);

    let entries = vec![
        TranscriptEntry::new(MeetingSource::System, 1_000, 3_000, "Enroll River one."),
        TranscriptEntry::new(MeetingSource::System, 4_000, 6_000, "Enroll Sage one."),
        TranscriptEntry::new(MeetingSource::System, 7_000, 9_000, "Enroll River two."),
        TranscriptEntry::new(MeetingSource::System, 10_000, 12_000, "Enroll Sage two."),
        TranscriptEntry::new(MeetingSource::System, 13_000, 15_000, "Enroll River three."),
        TranscriptEntry::new(MeetingSource::System, 16_000, 18_000, "Enroll Sage three."),
        TranscriptEntry::new(MeetingSource::System, 19_000, 21_000, "Enroll River four."),
        TranscriptEntry::new(MeetingSource::System, 22_000, 24_000, "Enroll Sage four."),
        // Case 1: River -> Them (500 ms River voice) -> River
        TranscriptEntry::new(MeetingSource::System, 26_000, 28_800, "Before the blink."),
        TranscriptEntry::new(MeetingSource::System, 29_300, 29_800, "and right through"),
        TranscriptEntry::new(MeetingSource::System, 30_900, 33_500, "after the blink."),
        // Case 2: Sage -> Them (500 ms River voice, not sandwiched) -> River
        TranscriptEntry::new(MeetingSource::System, 36_000, 38_800, "Sage sets context."),
        TranscriptEntry::new(MeetingSource::System, 39_300, 39_800, "brief phrase"),
        TranscriptEntry::new(MeetingSource::System, 40_900, 43_500, "River continues."),
        // Case 3: River -> Them (500 ms Sage interjection) -> River
        TranscriptEntry::new(MeetingSource::System, 46_000, 48_800, "River starts point."),
        TranscriptEntry::new(MeetingSource::System, 49_300, 49_800, "Yeah."),
        TranscriptEntry::new(MeetingSource::System, 50_900, 53_500, "River finishes."),
        // Case 4: River -> Them (River + Sage crosstalk) -> River
        TranscriptEntry::new(MeetingSource::System, 56_000, 58_800, "River lead-in."),
        TranscriptEntry::new(MeetingSource::System, 59_300, 60_400, "Wait no hold on"),
        TranscriptEntry::new(MeetingSource::System, 60_900, 63_500, "River wrap-up."),
    ];

    let lit_river = [
        (1_000_u64, 3_000_u64),
        (7_000, 9_000),
        (13_000, 15_000),
        (19_000, 21_000),
        (26_000, 28_800),
        (30_900, 33_500),
        (40_900, 43_500),
        (46_000, 48_800),
        (50_900, 53_500),
        (56_000, 58_800),
        (60_900, 63_500),
    ];
    let lit_sage = [
        (4_000_u64, 6_000_u64),
        (10_000, 12_000),
        (16_000, 18_000),
        (22_000, 24_000),
        (36_000, 38_800),
    ];

    let mut ev = vec![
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
    ];
    for step in 0..=140_u64 {
        let at_ms = step * 500;
        let holder = if lit_river
            .iter()
            .any(|&(s, e)| at_ms >= s + 500 && at_ms <= e + 1_000)
        {
            Some(p2)
        } else if lit_sage
            .iter()
            .any(|&(s, e)| at_ms >= s + 500 && at_ms <= e + 1_000)
        {
            Some(p3)
        } else {
            None
        };
        ev.push(Evidence::Floor {
            at_ms,
            holder,
            local_speaking: false,
            took_ms: 4,
        });
    }

    let (p1_entries, p1_attrs) = resolve_entries(&entries, &[], &ev, Calibration::Unproven);
    let mut cache = SessionVoiceCache::default();
    let (vp_entries, vp_attrs) = refine_with_voiceprints(
        (&dir, &onnx),
        p1_entries,
        &[],
        p1_attrs,
        &ev,
        Calibration::Unproven,
        &mut cache,
    );
    let named = name_lines(&vp_entries, &vp_attrs, &ev);
    let labels: Vec<&str> = named
        .entries
        .iter()
        .map(|e| Labels::by_track(&named.speakers).of(e).as_str())
        .collect();

    // Case 1 bridged to River; Cases 2 (un-sandwiched), 3 (Sage interjection), and 4 (crosstalk) stay Them!
    assert_eq!(&labels[8..11], &["River", "River", "River"]);
    assert_eq!(&labels[11..14], &["Sage", "Them", "River"]);
    assert_eq!(&labels[14..17], &["River", "Them", "River"]);
    assert_eq!(&labels[17..20], &["River", "Them", "River"]);

    // Direct gate check: > 2.5 s span (`2_700 ms`) is rejected by `decide_sandwich_speaker`.
    let mut cands = HashMap::new();
    cands.insert(
        p2,
        (0..4).map(|_| (1_600, unit_emb(1.0, 0.0, 0.0))).collect(),
    );
    cands.insert(
        p3,
        (0..4).map(|_| (1_600, unit_emb(0.0, 1.0, 0.0))).collect(),
    );
    let unit_bank = VoiceBank::from_candidates(&[p2, p3], &cands);
    let empty_floor = Floor::default();
    // Moderate-SNR 1.5 s turn (`cos = 0.39 < 0.41` blind zero-ring) passes sandwich gate for p2,
    // fails when target is p3, and fails when duration > 2.5 s (`2_700 ms`).
    let mod_p2 = Embedding::from_raw(vec![0.39, 0.05, 0.919]).unwrap();
    assert_eq!(
        decide_unnamed_speaker(
            (1_000, 2_500),
            &mod_p2,
            &unit_bank,
            (&empty_floor, &empty_floor),
            None
        ),
        None
    );
    assert_eq!(
        decide_sandwich_speaker(
            (1_000, 2_500),
            1_500,
            &mod_p2,
            p2,
            &unit_bank,
            (&empty_floor, &empty_floor),
        ),
        Some(p2)
    );
    assert_eq!(
        decide_sandwich_speaker(
            (1_000, 2_500),
            1_500,
            &mod_p2,
            p3,
            &unit_bank,
            (&empty_floor, &empty_floor),
        ),
        None
    );
    assert_eq!(
        decide_sandwich_speaker(
            (1_000, 3_700),
            2_700,
            &mod_p2,
            p2,
            &unit_bank,
            (&empty_floor, &empty_floor),
        ),
        None
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn floor_wordless_handoff_splits_confirmed_untimed_turn_and_abstains_on_disagreement_missing_clause_or_native_words()
 {
    use crate::meeting::Labels;
    use crate::meeting::entry::WordTiming;
    use crate::meeting::speakers::handoff::resolve_entries;
    use crate::meeting::speakers::names::name_lines;

    let dir = std::env::temp_dir().join(format!("hex-vp-wordless-handoff-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let onnx = dir.join("synth.onnx");
    write_test_embedder_onnx(&onnx);

    let p1 = ParticipantKey::numbered(1);
    let p2 = ParticipantKey::numbered(2);
    let p3 = ParticipantKey::numbered(3);
    let p4 = ParticipantKey::numbered(4);

    let wav_spans = vec![
        // Clean solo enrollments (`2.0 s` each, `2.0 s` apart so zero `Handover` touches guard margins):
        (1_000_u64, 3_000_u64, 2_u32, 1.0_f32),
        (5_000, 7_000, 3, 1.0),
        (9_000, 11_000, 4, 1.0),
        (13_000, 15_000, 2, 1.0),
        (17_000, 19_000, 3, 1.0),
        (21_000, 23_000, 4, 1.0),
        (25_000, 27_000, 2, 1.0),
        (29_000, 31_000, 3, 1.0),
        (33_000, 35_000, 2, 1.0),
        (37_000, 39_000, 3, 1.0),
        // Case 1 (`42_000..50_000`, 8.0 s, switch at `45_600` -> exact `f = 0.45`):
        // River speaks `42_000..45_600`, Sage speaks `45_600..50_000`.
        (42_000, 45_600, 2, 1.0),
        (45_600, 50_000, 3, 1.0),
        // Case 2 (`52_000..60_000`, `f = 0.45` floor switch, CAM++ disagrees on right half:
        // River speaks BOTH halves `52_000..60_000` -> must NOT split!):
        (52_000, 60_000, 2, 1.0),
        // Case 3 (`62_000..70_000`, `f = 0.45` floor switch, CAM++ disagrees on left half:
        // Quinn `p4` speaks left half while floor showed River -> must NOT split, stays `Them`!):
        (62_000, 65_600, 4, 1.0),
        (65_600, 70_000, 3, 1.0),
        // Case 4 (`72_000..80_000`, `f = 0.45` floor switch, crosstalk on right half:
        // River + Sage speak simultaneously on `75_600..80_000` -> must NOT split, stays `Them`!):
        (72_000, 75_600, 2, 1.0),
        (75_600, 80_000, 2, 1.0),
        (75_600, 80_000, 3, 1.0),
        // Case 5 (`82_000..90_000`, `f = 0.45` floor switch, CAM++ confirms both halves,
        // but NO clause boundary exists within `f +- 0.28` -> must NOT split, stays `Them`!):
        (82_000, 85_600, 2, 1.0),
        (85_600, 90_000, 3, 1.0),
        // Case 6 (`92_000..100_000`, `f = 0.55` floor switch at `96_400`, CAM++ confirms both,
        // only `!` is at char fraction `0.07` outside `0.55 +- 0.28` -> must NOT split, stays `Them`!):
        (92_000, 96_400, 2, 1.0),
        (96_400, 100_000, 3, 1.0),
        // Case 7 (`102_000..103_600`, rapid `< 1.8 s` `1.6 s` exchange at `f = 0.50`,
        // River `102_000..102_800` + Sage `102_800..103_600` -> splits cleanly!):
        (102_000, 102_800, 2, 1.0),
        (102_800, 103_600, 3, 1.0),
        // Case 8 (`106_000..114_000`, `f = 0.45` switch at `109_600`, comma fallback `,`):
        (106_000, 109_600, 2, 1.0),
        (109_600, 114_000, 3, 1.0),
        // Case 9 (`116_000..117_600`, rapid `1.6 s` exchange where right speaker `p5` is unenrolled:
        // must abstain to `Them` and never mislabel `p5`'s words as `River`!):
        (116_000, 116_800, 2, 1.0),
        (116_800, 117_600, 9, 1.0),
    ];
    write_mixed_fm_wav(&dir.join("system.wav"), 122_000, &wav_spans);

    let entries = vec![
        TranscriptEntry::new(MeetingSource::System, 1_000, 3_000, "River enroll one."),
        TranscriptEntry::new(MeetingSource::System, 5_000, 7_000, "Sage enroll one."),
        TranscriptEntry::new(MeetingSource::System, 9_000, 11_000, "Quinn enroll one."),
        TranscriptEntry::new(MeetingSource::System, 13_000, 15_000, "River enroll two."),
        TranscriptEntry::new(MeetingSource::System, 17_000, 19_000, "Sage enroll two."),
        TranscriptEntry::new(MeetingSource::System, 21_000, 23_000, "Quinn enroll two."),
        TranscriptEntry::new(MeetingSource::System, 25_000, 27_000, "River enroll three."),
        TranscriptEntry::new(MeetingSource::System, 29_000, 31_000, "Sage enroll three."),
        TranscriptEntry::new(MeetingSource::System, 33_000, 35_000, "River enroll four."),
        TranscriptEntry::new(MeetingSource::System, 37_000, 39_000, "Sage enroll four."),
        // Case 1: Untimed A -> B at f = 0.45 -> snaps to `!` (preferred over `,`).
        TranscriptEntry::new(
            MeetingSource::System,
            42_000,
            50_000,
            "That makes total sense! By the way, we should check the build.",
        ),
        // Case 2: CAM++ disagrees on right half (River spoke entire turn).
        TranscriptEntry::new(
            MeetingSource::System,
            52_000,
            60_000,
            "That makes total sense! By the way, we should check the build.",
        ),
        // Case 3: CAM++ disagrees on left half (Quinn spoke left half).
        TranscriptEntry::new(
            MeetingSource::System,
            62_000,
            70_000,
            "That makes total sense! By the way, we should check the build.",
        ),
        // Case 4: Simultaneous River + Sage crosstalk on right half.
        TranscriptEntry::new(
            MeetingSource::System,
            72_000,
            80_000,
            "That makes total sense! By the way, we should check the build.",
        ),
        // Case 5: No clause boundary inside the turn.
        TranscriptEntry::new(
            MeetingSource::System,
            82_000,
            90_000,
            "We should check the build right after we finish reviewing the deployment logs.",
        ),
        // Case 6: Only `!` is at 0.07, outside `0.55 +- 0.28`.
        TranscriptEntry::new(
            MeetingSource::System,
            92_000,
            100_000,
            "Agreed! Now we should check every single build target across the workspace before shipping tomorrow.",
        ),
        // Case 7: Rapid 1.6 s (`< 1.8 s`) exchange.
        TranscriptEntry::new(
            MeetingSource::System,
            102_000,
            103_600,
            "Agreed! Let's ship it.",
        ),
        // Case 8: Clause `,` fallback when no `.?!` exists within `f +- 0.28`.
        TranscriptEntry::new(
            MeetingSource::System,
            106_000,
            114_000,
            "Yeah that sounds right, we should check the build tomorrow.",
        ),
        // Case 9: Unenrolled second speaker on rapid `1.6 s` turn stays `Them`.
        TranscriptEntry::new(
            MeetingSource::System,
            116_000,
            117_600,
            "Sounds good! I agree.",
        ),
    ];

    let solo_river = [
        (1_000_u64, 3_000_u64),
        (13_000, 15_000),
        (25_000, 27_000),
        (33_000, 35_000),
    ];
    let solo_sage = [
        (5_000_u64, 7_000_u64),
        (17_000, 19_000),
        (29_000, 31_000),
        (37_000, 39_000),
    ];
    let solo_quinn = [(9_000_u64, 11_000_u64), (21_000, 23_000)];
    let p5 = ParticipantKey::numbered(5);
    let handoffs_45 = [
        (42_000_u64, 45_600_u64, 50_000_u64),
        (52_000, 55_600, 60_000),
        (62_000, 65_600, 70_000),
        (72_000, 75_600, 80_000),
        (82_000, 85_600, 90_000),
        (92_000, 96_400, 100_000),
        (102_000, 102_800, 103_600),
        (106_000, 109_600, 114_000),
    ];

    let mut ev = vec![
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
        Evidence::Participant(Participant {
            at_ms: 0,
            key: p5,
            name: SpeakerName::parse("Guest"),
            is_local: false,
        }),
    ];
    // 100 ms leaf polling (`Timing::default()` has `onset_lag_ms = 500`, `release_tail_ms = 1_000` -> `trim = 500`),
    // so a direct `Holder(River) -> Holder(Sage)` transition at `at_ms = switch_ms + 500` places `Handover`
    // right at `switch_ms` (`f = 0.45` on Cases 1..5 & 8, `f = 0.55` on Case 6, `f = 0.50` on Cases 7 & 9).
    for step in 0..=1_210_u64 {
        let at_ms = step * 100;
        let holder = if solo_river
            .iter()
            .any(|&(s, e)| at_ms >= s + 500 && at_ms <= e + 1_000)
            || handoffs_45
                .iter()
                .any(|&(s, sw, _)| at_ms >= s + 500 && at_ms < sw + 500)
            || (116_500..117_300).contains(&at_ms)
        {
            Some(p2)
        } else if solo_sage
            .iter()
            .any(|&(s, e)| at_ms >= s + 500 && at_ms <= e + 1_000)
            || handoffs_45
                .iter()
                .any(|&(_, sw, e)| at_ms >= sw + 500 && at_ms <= e + 1_000)
        {
            Some(p3)
        } else if solo_quinn
            .iter()
            .any(|&(s, e)| at_ms >= s + 500 && at_ms <= e + 1_000)
        {
            Some(p4)
        } else if (117_300..=118_600).contains(&at_ms) {
            Some(p5)
        } else {
            None
        };
        ev.push(Evidence::Floor {
            at_ms,
            holder,
            local_speaking: false,
            took_ms: 4,
        });
    }

    let (p1_entries, p1_attrs) = resolve_entries(&entries, &[], &ev, Calibration::Unproven);
    let mut cache = SessionVoiceCache::default();
    let (vp_entries, vp_attrs) = refine_with_voiceprints(
        (&dir, &onnx),
        p1_entries,
        &[],
        p1_attrs,
        &ev,
        Calibration::Unproven,
        &mut cache,
    );
    let named = name_lines(&vp_entries, &vp_attrs, &ev);
    let labels = Labels::by_track(&named.speakers);
    let shown: Vec<(&str, &str)> = named
        .entries
        .iter()
        .skip(10)
        .map(|e| (labels.of(e).as_str(), e.text.as_str()))
        .collect();

    assert_eq!(
        shown,
        vec![
            // Case 1 split cleanly into River + Sage at `!`:
            ("River", "That makes total sense!"),
            ("Sage", "By the way, we should check the build."),
            // Case 2 unsplit (CAM++ saw River on both halves, never misattributed right half to Sage):
            (
                "Them",
                "That makes total sense! By the way, we should check the build.",
            ),
            // Case 3 unsplit + `Them` (CAM++ saw Quinn != River on left half):
            (
                "Them",
                "That makes total sense! By the way, we should check the build.",
            ),
            // Case 4 unsplit + `Them` (crosstalk on right half):
            (
                "Them",
                "That makes total sense! By the way, we should check the build.",
            ),
            // Case 5 unsplit + `Them` (no clause boundary inside turn):
            (
                "Them",
                "We should check the build right after we finish reviewing the deployment logs.",
            ),
            // Case 6 unsplit + `Them` (`!` at 0.07 outside `0.55 +- 0.28`):
            (
                "Them",
                "Agreed! Now we should check every single build target across the workspace before shipping tomorrow.",
            ),
            // Case 7 rapid `< 1.8 s` turn split cleanly into River + Sage:
            ("River", "Agreed!"),
            ("Sage", "Let's ship it."),
            // Case 8 clause `,` fallback split cleanly into River + Sage:
            ("River", "Yeah that sounds right,"),
            ("Sage", "we should check the build tomorrow."),
            // Case 9 unenrolled second speaker abstains safely to `Them`:
            ("Them", "Sounds good! I agree."),
        ]
    );

    // Parakeet timed path (`native_words` present) stays completely untouched: an unpunctuated
    // `A -> B` turn with `WordTiming`s still splits at the exact inter-word pause in Phase 1!
    let timed_words = vec![
        WordTiming {
            start_ms: 82_000,
            end_ms: 83_500,
            text: "We should check".to_owned(),
        },
        WordTiming {
            start_ms: 83_550,
            end_ms: 85_400,
            text: "the build".to_owned(),
        },
        WordTiming {
            start_ms: 85_850,
            end_ms: 87_800,
            text: "right after".to_owned(),
        },
        WordTiming {
            start_ms: 87_850,
            end_ms: 90_000,
            text: "we review logs".to_owned(),
        },
    ];
    let timed_entry = [TranscriptEntry::new(
        MeetingSource::System,
        82_000,
        90_000,
        "We should check the build right after we review logs",
    )];
    let (t_p1_entries, t_p1_attrs) = resolve_entries(
        &timed_entry,
        std::slice::from_ref(&timed_words),
        &ev,
        Calibration::Unproven,
    );
    let timed_words_after_p1 = vec![timed_words[..2].to_vec(), timed_words[2..].to_vec()];
    let (t_vp_entries, t_vp_attrs) = refine_with_voiceprints(
        (&dir, &onnx),
        t_p1_entries,
        &timed_words_after_p1,
        t_p1_attrs,
        &ev,
        Calibration::Unproven,
        &mut cache,
    );
    let t_named = name_lines(&t_vp_entries, &t_vp_attrs, &ev);
    let t_labels = Labels::by_track(&t_named.speakers);
    let t_shown: Vec<(&str, &str)> = t_named
        .entries
        .iter()
        .map(|e| (t_labels.of(e).as_str(), e.text.as_str()))
        .collect();
    assert_eq!(
        t_shown,
        vec![
            ("River", "We should check the build"),
            ("Sage", "right after we review logs"),
        ]
    );

    // Direct `confirm_handoff_half` check on twin / cocktail / opposing-speaker bleed:
    let mut cands = HashMap::new();
    cands.insert(
        p2,
        (0..4).map(|_| (1_600, unit_emb(1.0, 0.0, 0.0))).collect(),
    );
    cands.insert(
        p3,
        (0..4).map(|_| (1_600, unit_emb(0.0, 1.0, 0.0))).collect(),
    );
    let unit_bank = VoiceBank::from_candidates(&[p2, p3], &cands);
    assert!(super::confirm_handoff_half(
        (1_000, 2_200),
        &Embedding::from_raw(vec![0.45, 0.05, 0.892]).unwrap(),
        p2,
        p3,
        &unit_bank,
    ));
    assert!(!super::confirm_handoff_half(
        (1_000, 2_200),
        &Embedding::from_raw(vec![0.45, 0.05, 0.892]).unwrap(),
        p3,
        p2,
        &unit_bank,
    ));
    assert!(!super::confirm_handoff_half(
        (1_000, 2_200),
        &Embedding::from_raw(vec![0.55, 0.50, 0.669]).unwrap(),
        p2,
        p3,
        &unit_bank,
    ));

    let _ = fs::remove_dir_all(&dir);
}
