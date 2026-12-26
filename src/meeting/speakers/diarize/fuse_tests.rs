use super::{FuseEvidence, Fused, fuse, promote_voice_ids, reserve_live_ids};
use crate::meeting::speakers::evidence::{Interval, ParticipantKey};
use crate::meeting::speakers::names::Named;
use crate::meeting::speakers::resolve::{Attribution, Said, Why, WhyNot};
use crate::meeting::speakers::{NameSource, SpeakerId, SpeakerName, Speakers, VoiceCluster};
use crate::meeting::{MeetingSource, TranscriptEntry};

const ALICE: u32 = 2;
const BOB: u32 = 3;
const LOCAL: u32 = 1;

fn key(n: u32) -> ParticipantKey {
    ParticipantKey::numbered(n)
}

fn line(start_s: u64, end_s: u64, speaker: Option<&SpeakerId>) -> TranscriptEntry {
    let mut entry = TranscriptEntry::new(MeetingSource::System, start_s * 1000, end_s * 1000, "hi");
    entry.speaker = speaker.cloned();
    entry
}

fn mic(start_s: u64, end_s: u64) -> TranscriptEntry {
    TranscriptEntry::new(
        MeetingSource::Microphone,
        start_s * 1000,
        end_s * 1000,
        "me",
    )
}

fn said(start_s: u64, end_s: u64, said: Said) -> Attribution {
    Attribution {
        span: Interval::new(start_s * 1000, end_s * 1000),
        said,
    }
}

fn by(start_s: u64, end_s: u64, who: u32) -> Attribution {
    said(start_s, end_s, Said::By(key(who), Why::HeldFloor))
}

/// One meeting table: Alice and Bob as call-app participants, then the
/// voice clusters the diarizer minted after them, `Speaker 1` and `Speaker 2`.
struct Tables {
    known: Speakers,
    names: Speakers,
    voices: Speakers,
    alice: SpeakerId,
    bob: SpeakerId,
    v1: SpeakerId,
    v2: SpeakerId,
}

fn tables() -> Tables {
    let mut known = Speakers::default();
    let alice = known.add(SpeakerName::parse("Alice").unwrap(), NameSource::CallApp);
    known.0[0].key = Some(key(ALICE));
    let bob = known.add(SpeakerName::parse("Bob").unwrap(), NameSource::CallApp);
    known.0[1].key = Some(key(BOB));
    let names = known.clone();
    let v1 = known.add_voice(VoiceCluster::numbered(1).unwrap());
    let v2 = known.add_voice(VoiceCluster::numbered(2).unwrap());
    let voices = Speakers(known.0[2..].to_vec());
    Tables {
        known,
        names,
        voices,
        alice,
        bob,
        v1,
        v2,
    }
}

/// Fuses with the same attributions trusted and final.
fn run(
    t: &Tables,
    named: Vec<TranscriptEntry>,
    originals: &[TranscriptEntry],
    voices: Vec<TranscriptEntry>,
    attributions: Vec<Attribution>,
) -> Fused {
    let evidence = FuseEvidence {
        trusted: attributions.clone(),
        attributions,
    };
    run_with(t, named, originals, voices, evidence)
}

fn run_with(
    t: &Tables,
    named: Vec<TranscriptEntry>,
    originals: &[TranscriptEntry],
    voices: Vec<TranscriptEntry>,
    evidence: FuseEvidence,
) -> Fused {
    let named = Named {
        speakers: t.names.clone(),
        entries: named,
    };
    let diarized = Named {
        speakers: t.voices.clone(),
        entries: voices,
    };
    fuse(named, originals, &diarized, &evidence)
}

fn unnamed(entries: &[TranscriptEntry]) -> Vec<TranscriptEntry> {
    entries
        .iter()
        .cloned()
        .map(|mut e| {
            e.speaker = None;
            e
        })
        .collect()
}

fn speakers_of(out: &Fused) -> Vec<Option<SpeakerId>> {
    out.named
        .entries
        .iter()
        .map(|e| e.speaker.clone())
        .collect()
}

#[test]
fn a_named_voice_names_its_later_lines_and_another_voice_stays_anonymous() {
    let t = tables();
    let named = vec![
        line(0, 3, Some(&t.alice)),
        mic(3, 4),
        line(5, 8, Some(&t.alice)),
        line(10, 13, None),
        line(15, 18, None),
    ];
    let originals = unnamed(&named);
    let voices = vec![
        line(0, 3, Some(&t.v1)),
        mic(3, 4),
        line(5, 8, Some(&t.v1)),
        line(10, 13, Some(&t.v1)),
        line(15, 18, Some(&t.v2)),
    ];
    let out = run(
        &t,
        named,
        &originals,
        voices,
        vec![by(0, 3, ALICE), by(5, 8, ALICE)],
    );
    assert_eq!(
        speakers_of(&out),
        vec![
            Some(t.alice.clone()),
            None,
            Some(t.alice.clone()),
            Some(t.alice.clone()),
            Some(t.v2.clone()),
        ]
    );
    assert!(out.named.speakers.find(&t.v2).is_some());
    assert!(out.named.speakers.find(&t.v1).is_none());
    assert_eq!(out.promoted, vec![(t.v1.clone(), t.alice.clone())]);
}

#[test]
fn a_line_with_a_short_uncertain_boundary_takes_its_voice_name() {
    let t = tables();
    let named = vec![
        line(0, 3, Some(&t.alice)),
        line(4, 7, Some(&t.alice)),
        line(8, 12, None),
    ];
    let originals = unnamed(&named);
    let voices = vec![
        line(0, 3, Some(&t.v1)),
        line(4, 7, Some(&t.v1)),
        line(8, 12, Some(&t.v1)),
    ];
    let attributions = vec![
        by(0, 3, ALICE),
        by(4, 7, ALICE),
        by(8, 11, ALICE),
        said(11, 12, Said::ByNobody(WhyNot::FloorChanged)),
    ];
    let out = run(&t, named, &originals, voices, attributions);
    assert_eq!(out.named.entries[2].speaker, Some(t.alice.clone()));
}

#[test]
fn a_line_another_attribution_names_someone_else_in_stays_them() {
    let t = tables();
    let named = vec![
        line(0, 3, Some(&t.alice)),
        line(4, 7, Some(&t.alice)),
        line(8, 12, None),
    ];
    let originals = unnamed(&named);
    let voices = vec![
        line(0, 3, Some(&t.v1)),
        line(4, 7, Some(&t.v1)),
        line(8, 12, Some(&t.v1)),
    ];
    let attributions = vec![
        by(0, 3, ALICE),
        by(4, 7, ALICE),
        by(8, 10, BOB),
        said(10, 12, Said::ByNobody(WhyNot::NobodyHeldFloor)),
    ];
    let out = run(&t, named, &originals, voices, attributions);
    assert_eq!(out.named.entries[2].speaker, None);
}

#[test]
fn user_corrections_are_never_overridden() {
    let t = tables();
    let named = vec![
        line(0, 3, Some(&t.alice)),
        line(4, 7, Some(&t.alice)),
        line(8, 11, None),
        line(12, 15, None),
        line(16, 19, None),
    ];
    let originals = unnamed(&named);
    let voices = vec![
        line(0, 3, Some(&t.v1)),
        line(4, 7, Some(&t.v1)),
        line(8, 11, Some(&t.v1)),
        line(12, 15, Some(&t.v1)),
        line(16, 19, Some(&t.v2)),
    ];
    let attributions = vec![
        by(0, 3, ALICE),
        by(4, 7, ALICE),
        // "Not sure", and "that was me" on the remote track.
        said(8, 11, Said::ByNobody(WhyNot::Corrected)),
        said(12, 15, Said::By(key(LOCAL), Why::Corrected)),
        said(16, 19, Said::ByNobody(WhyNot::Corrected)),
    ];
    let out = run(&t, named, &originals, voices, attributions);
    assert_eq!(
        speakers_of(&out)[2..],
        [None, None, None],
        "neither a cluster's name nor Speaker N replaces a correction"
    );
}

#[test]
fn a_cluster_with_conflicting_names_names_nobody() {
    let t = tables();
    let named = vec![
        line(0, 3, Some(&t.alice)),
        line(4, 7, Some(&t.bob)),
        line(8, 11, Some(&t.alice)),
        line(12, 15, Some(&t.bob)),
        line(16, 19, None),
    ];
    let originals = unnamed(&named);
    let voices: Vec<_> = named
        .iter()
        .map(|e| line(e.start_ms / 1000, e.end_ms / 1000, Some(&t.v1)))
        .collect();
    let attributions = vec![
        by(0, 3, ALICE),
        by(4, 7, BOB),
        by(8, 11, ALICE),
        by(12, 15, BOB),
    ];
    let out = run(&t, named, &originals, voices, attributions);
    assert_eq!(out.named.entries[4].speaker, Some(t.v1.clone()));
    assert!(out.promoted.is_empty());
}

#[test]
fn voiceprint_guesses_never_vote_for_a_cluster() {
    let t = tables();
    // Bob never lit up; voiceprints wrongly gave two of his turns to Alice.
    let named = vec![
        line(0, 3, Some(&t.alice)),
        line(4, 7, Some(&t.alice)),
        line(8, 11, Some(&t.alice)),
        line(12, 15, Some(&t.alice)),
        line(16, 19, None),
    ];
    let originals = unnamed(&named);
    let voices = vec![
        line(0, 3, Some(&t.v1)),
        line(4, 7, Some(&t.v1)),
        line(8, 11, Some(&t.v2)),
        line(12, 15, Some(&t.v2)),
        line(16, 19, Some(&t.v2)),
    ];
    let evidence = FuseEvidence {
        trusted: vec![by(0, 3, ALICE), by(4, 7, ALICE)],
        attributions: vec![
            by(0, 3, ALICE),
            by(4, 7, ALICE),
            by(8, 11, ALICE),
            by(12, 15, ALICE),
        ],
    };
    let out = run_with(&t, named, &originals, voices, evidence);
    assert_eq!(out.promoted, vec![(t.v1.clone(), t.alice.clone())]);
    assert_eq!(out.named.entries[4].speaker, Some(t.v2.clone()));
}

#[test]
fn one_named_line_split_in_two_counts_once() {
    let t = tables();
    let named = vec![line(0, 6, Some(&t.alice)), line(8, 12, None)];
    let originals = unnamed(&named);
    let voices = vec![
        line(0, 3, Some(&t.v1)),
        line(3, 6, Some(&t.v1)),
        line(8, 12, Some(&t.v1)),
    ];
    let out = run(&t, named, &originals, voices, vec![by(0, 6, ALICE)]);
    assert!(out.promoted.is_empty());
    assert_eq!(out.named.entries[1].speaker, Some(t.v1.clone()));
}

#[test]
fn a_few_named_lines_do_not_name_a_mostly_unnamed_voice() {
    let t = tables();
    let mut named = vec![line(0, 2, Some(&t.alice)), line(3, 5, Some(&t.alice))];
    let mut voices = vec![line(0, 2, Some(&t.v1)), line(3, 5, Some(&t.v1))];
    for i in 0..8 {
        let start = 10 + i * 6;
        named.push(line(start, start + 5, None));
        voices.push(line(start, start + 5, Some(&t.v1)));
    }
    let originals = unnamed(&named);
    let out = run(
        &t,
        named,
        &originals,
        voices,
        vec![by(0, 2, ALICE), by(3, 5, ALICE)],
    );
    assert!(out.promoted.is_empty());
}

#[test]
fn one_person_names_at_most_one_cluster() {
    let t = tables();
    let named = vec![
        line(0, 4, Some(&t.alice)),
        line(5, 9, Some(&t.alice)),
        line(10, 13, Some(&t.alice)),
        line(14, 17, Some(&t.alice)),
        line(18, 21, None),
        line(22, 25, None),
    ];
    let originals = unnamed(&named);
    let voices = vec![
        line(0, 4, Some(&t.v1)),
        line(5, 9, Some(&t.v1)),
        line(10, 13, Some(&t.v2)),
        line(14, 17, Some(&t.v2)),
        line(18, 21, Some(&t.v1)),
        line(22, 25, Some(&t.v2)),
    ];
    let attributions = vec![
        by(0, 4, ALICE),
        by(5, 9, ALICE),
        by(10, 13, ALICE),
        by(14, 17, ALICE),
    ];
    let out = run(&t, named, &originals, voices, attributions);
    assert_eq!(out.promoted, vec![(t.v1.clone(), t.alice.clone())]);
    assert_eq!(out.named.entries[4].speaker, Some(t.alice.clone()));
    assert_eq!(out.named.entries[5].speaker, Some(t.v2.clone()));
}

#[test]
fn naming_splits_stay_and_named_lines_are_never_resplit() {
    let t = tables();
    // Naming split one original line at a handoff; the diarizer split it elsewhere.
    let originals = vec![line(0, 6, None), line(7, 10, None), line(11, 14, None)];
    let named = vec![
        line(0, 4, Some(&t.alice)),
        line(4, 6, Some(&t.bob)),
        line(7, 10, Some(&t.alice)),
        line(11, 14, None),
    ];
    let voices = vec![
        line(0, 2, Some(&t.v1)),
        line(2, 6, Some(&t.v2)),
        line(7, 10, Some(&t.v1)),
        line(11, 14, Some(&t.v2)),
    ];
    let attributions = vec![by(0, 4, ALICE), by(4, 6, BOB), by(7, 10, ALICE)];
    let out = run(&t, named.clone(), &originals, voices, attributions);
    assert_eq!(out.named.entries.len(), named.len());
    assert_eq!(&out.named.entries[..3], &named[..3]);
}

#[test]
fn without_voice_clusters_the_named_transcript_is_unchanged() {
    let t = tables();
    let named = vec![line(0, 3, Some(&t.alice)), mic(3, 4), line(5, 8, None)];
    let originals = unnamed(&named);
    let evidence = FuseEvidence::default();
    let diarized = Named {
        speakers: Speakers::default(),
        entries: originals.clone(),
    };
    let out = fuse(
        Named {
            speakers: t.names.clone(),
            entries: named.clone(),
        },
        &originals,
        &diarized,
        &evidence,
    );
    assert_eq!(out.named.entries, named);
    assert_eq!(out.named.speakers, t.names);
}

#[test]
fn a_voice_that_takes_a_new_name_keeps_its_id() {
    let mut t = tables();
    let mut fused = Fused {
        named: Named {
            speakers: Speakers(vec![t.known.0[0].clone(), t.known.0[3].clone()]),
            entries: vec![
                line(0, 3, Some(&t.alice)),
                line(4, 7, Some(&t.alice)),
                line(8, 11, Some(&t.v2)),
            ],
        },
        promoted: vec![(t.v1.clone(), t.alice.clone())],
    };
    // Alice's id was minted this pass; Speaker 1 was shown before.
    promote_voice_ids(&mut fused, std::slice::from_ref(&t.alice), &mut t.known);
    assert_eq!(
        speakers_of(&fused),
        vec![Some(t.v1.clone()), Some(t.v1.clone()), Some(t.v2.clone())]
    );
    assert_eq!(fused.named.speakers.display(&t.v1), Some("Alice"));
    assert!(t.known.find(&t.alice).is_none());
    let row = t.known.find(&t.v1).unwrap();
    assert_eq!(row.key, Some(key(ALICE)));
    assert_eq!(t.known.display(&t.v1), Some("Alice"));
}

#[test]
fn a_known_person_keeps_their_id_over_their_voice() {
    let mut t = tables();
    let mut fused = Fused {
        named: Named {
            speakers: Speakers(vec![t.known.0[0].clone()]),
            entries: vec![line(0, 3, Some(&t.alice))],
        },
        promoted: vec![(t.v1.clone(), t.alice.clone())],
    };
    promote_voice_ids(&mut fused, &[], &mut t.known);
    assert_eq!(fused.named.entries[0].speaker, Some(t.alice.clone()));
    assert!(t.known.find(&t.v1).is_some());
}

#[test]
fn finalization_reserves_ids_the_live_table_dropped() {
    let t = tables();
    let mut saved = t.names.clone();
    reserve_live_ids(&mut saved, &t.known);
    assert!(saved.find(&t.v1).is_some());
    assert!(saved.find(&t.v2).is_some());
    assert_eq!(saved.0.len(), 4);
    assert_ne!(saved.next_free_id(), t.v1);
    assert_ne!(saved.next_free_id(), t.v2);
}

#[test]
fn trusted_speech_by_a_nameless_participant_vetoes_a_merged_cluster() {
    let t = tables();
    const NAMELESS: u32 = 9;
    // Alice's two lit lines share a cluster with 15 s a nameless remote said.
    let named = vec![
        line(0, 3, Some(&t.alice)),
        line(4, 7, Some(&t.alice)),
        line(8, 13, None),
        line(14, 19, None),
        line(20, 25, None),
        line(26, 29, None),
    ];
    let originals = unnamed(&named);
    let voices: Vec<_> = originals
        .iter()
        .map(|e| line(e.start_ms / 1000, e.end_ms / 1000, Some(&t.v1)))
        .collect();
    let attributions = vec![
        by(0, 3, ALICE),
        by(4, 7, ALICE),
        by(8, 13, NAMELESS),
        by(14, 19, NAMELESS),
        by(20, 25, NAMELESS),
    ];
    let out = run(&t, named, &originals, voices, attributions);
    assert!(out.promoted.is_empty());
    assert_ne!(out.named.entries[5].speaker, Some(t.alice.clone()));
}

#[test]
fn partial_line_speech_by_someone_else_vetoes_a_merged_cluster() {
    let t = tables();
    // Bob's lines each have a short unlit boundary, so none is wholly his,
    // but most of each is: his trusted speech still counts against Alice.
    let named = vec![
        line(0, 3, Some(&t.alice)),
        line(4, 7, Some(&t.alice)),
        line(8, 11, None),
        line(12, 15, None),
        line(16, 19, None),
        line(20, 23, None),
    ];
    let originals = unnamed(&named);
    let voices: Vec<_> = originals
        .iter()
        .map(|e| line(e.start_ms / 1000, e.end_ms / 1000, Some(&t.v1)))
        .collect();
    let mut attributions = vec![by(0, 3, ALICE), by(4, 7, ALICE)];
    for start in [8, 12, 16] {
        attributions.push(by(start, start + 2, BOB));
        attributions.push(said(
            start + 2,
            start + 3,
            Said::ByNobody(WhyNot::FloorChanged),
        ));
    }
    let out = run(&t, named, &originals, voices, attributions);
    assert!(out.promoted.is_empty());
    assert_ne!(out.named.entries[5].speaker, Some(t.alice.clone()));
}

#[test]
fn a_promoted_cluster_id_is_never_reused_for_an_anonymous_voice() {
    let t = tables();
    let spans = |s: u64, e: u64| vec![Interval::new(s, e)];
    let history = |id: &SpeakerId| super::super::VoiceSpanHistory {
        entries: vec![(
            id.clone(),
            VoiceCluster::numbered(1).unwrap(),
            spans(0, 10_000),
        )],
    };
    let cluster_spans = vec![spans(0, 10_000), spans(20_000, 30_000)];

    // Speaker 1 (s3) is still anonymous: the overlapping cluster keeps it.
    let mut known = t.known.clone();
    let (_, ids) = history(&t.v1).alias_clusters(&[0, 1], &cluster_spans, 2, &mut known);
    assert_eq!(ids[0], Some(t.v1.clone()));

    // Speaker 1 took Alice's name: the cluster gets a fresh id, not hers.
    let mut known = t.known.clone();
    known.0[2].key = Some(key(ALICE));
    known.0[2].name = SpeakerName::parse("Alice");
    known.0[2].from = NameSource::CallApp;
    let (table, ids) = history(&t.v1).alias_clusters(&[0, 1], &cluster_spans, 2, &mut known);
    let fresh = ids[0].clone().unwrap();
    assert_ne!(fresh, t.v1);
    assert_ne!(table.display(&fresh), Some("Speaker 1"));
    assert_eq!(known.display(&t.v1), Some("Alice"));
}

#[test]
fn a_promoted_participant_keeps_their_reserved_voice_across_passes() {
    let t = tables();
    let mut known = t.known.clone();
    known.0[0].voice = VoiceCluster::numbered(1);
    // The next pass names Alice again, without a voice of her own.
    let named = Named {
        speakers: Speakers(vec![t.names.0[0].clone()]),
        entries: vec![line(0, 3, Some(&t.alice))],
    };
    let kept = named.keeping_ids(&mut known);
    assert_eq!(kept.entries[0].speaker, Some(t.alice.clone()));
    assert_eq!(known.0[0].voice, VoiceCluster::numbered(1));
}

#[test]
fn finalization_skips_clustering_when_nothing_could_change() {
    let t = tables();
    let named = Named {
        speakers: t.names.clone(),
        entries: vec![
            line(0, 3, Some(&t.alice)),
            mic(3, 4),
            line(5, 8, Some(&t.bob)),
        ],
    };
    assert!(super::nothing_to_fuse(&named, &t.names));
    assert!(
        !super::nothing_to_fuse(&named, &t.known),
        "an anonymous voice could still take a name"
    );
    let gap = Named {
        speakers: t.names.clone(),
        entries: vec![line(0, 3, Some(&t.alice)), line(5, 8, None)],
    };
    assert!(!super::nothing_to_fuse(&gap, &t.names));
}
