use std::time::{Duration, Instant};

use super::*;
use crate::meeting::speakers::{NameSource, SpeakerName};

static MUTE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn entry(source: MeetingSource, start_ms: u64, end_ms: u64, text: &str) -> TranscriptEntry {
    TranscriptEntry {
        source,
        start_ms,
        end_ms,
        text: text.to_owned(),
        speaker: None,
    }
}

#[test]
fn terms_normalization_trims_collapses_and_dedupes_preserving_first_casing() {
    let parsed = parse_terms_input("  Alex , \"Phoenix\", alex,  Project   Phoenix , , ");
    assert_eq!(parsed, vec!["Alex", "Phoenix", "Project Phoenix"]);
    assert_eq!(
        format_terms_input(&parsed),
        "Alex, Phoenix, Project Phoenix"
    );
}

#[test]
fn stage_one_matches_word_boundaries_possessives_and_phrases_without_substring_false_positives() {
    let terms = parse_terms_input("Alex, Phoenix, v2.0");
    assert_eq!(
        match_watch_term("Hey alex, do you have a minute?", &terms).as_deref(),
        Some("Alex")
    );
    assert_eq!(
        match_watch_term("What is Alex's call on the timeline?", &terms).as_deref(),
        Some("Alex")
    );
    assert_eq!(
        match_watch_term("We are cutting v2.0 tomorrow morning.", &terms).as_deref(),
        Some("v2.0")
    );
    // Prefix/substring collisions never fire.
    assert_eq!(
        match_watch_term("Alexander joined from London.", &terms),
        None
    );
    assert_eq!(
        match_watch_term("They phoenixed the old branch.", &terms),
        None
    );
    assert_eq!(
        match_watch_term("Version v2.01 is already out.", &terms),
        None
    );
}

#[test]
fn detector_watches_remote_system_turns_only_and_never_alerts_on_you_microphone() {
    let mut detector = RadarDetector::new();
    let terms = parse_terms_input("Alex, Phoenix");
    let speakers = Speakers::default();
    let t0 = Instant::now();

    let mic_only = vec![
        entry(
            MeetingSource::Microphone,
            0,
            2_000,
            "I told Alex we are shipping Phoenix today.",
        ),
        entry(MeetingSource::Microphone, 2_100, 4_000, "Phoenix is ready."),
    ];
    let (stage1, stage2) = detector.step("m1", &mic_only, &terms, &speakers, false, t0);
    assert_eq!(stage1, None);
    assert_eq!(
        stage2, None,
        "local microphone speech never triggers Stage 1 or Stage 2"
    );

    let mut with_remote = mic_only;
    with_remote.push(entry(
        MeetingSource::System,
        4_100,
        6_500,
        "Can someone ask Phoenix lead or Alex about latency?",
    ));
    let (stage1, stage2) = detector.step(
        "m1",
        &with_remote,
        &terms,
        &speakers,
        false,
        t0 + Duration::from_secs(1),
    );
    assert_eq!(stage2, None, "Stage 1 hit skips Stage 2 Jev");
    assert_eq!(
        stage1,
        Some(RadarUpdate::Triggered(RadarAlert {
            term: "Alex".into(),
            speaker: None,
            context: "Can someone ask Phoenix lead or Alex about latency?".into(),
            via_jev: false,
        }))
    );
}

#[test]
fn detector_resolves_live_speaker_names_and_enforces_25s_cooldown_with_preview_updates() {
    let mut detector = RadarDetector::new();
    let terms = parse_terms_input("Phoenix");
    let mut speakers = Speakers::default();
    let sam_id = speakers.add(SpeakerName::parse("Sam").unwrap(), NameSource::CallApp);
    let t0 = Instant::now();

    let mut entries = vec![TranscriptEntry {
        speaker: Some(sam_id.clone()),
        ..entry(
            MeetingSource::System,
            1_000,
            3_000,
            "Phoenix needs a sign-off today.",
        )
    }];
    let (first, _) = detector.step("m2", &entries, &terms, &speakers, false, t0);
    assert_eq!(
        first,
        Some(RadarUpdate::Triggered(RadarAlert {
            term: "Phoenix".into(),
            speaker: Some("Sam".into()),
            context: "Phoenix needs a sign-off today.".into(),
            via_jev: false,
        }))
    );

    // Repeated mention 10 s later (inside 25 s cooldown) updates preview instead of re-alerting.
    entries.push(TranscriptEntry {
        speaker: Some(sam_id.clone()),
        ..entry(
            MeetingSource::System,
            4_000,
            6_000,
            "Specifically the Phoenix rollout plan.",
        )
    });
    let (within_cooldown, _) = detector.step(
        "m2",
        &entries,
        &terms,
        &speakers,
        false,
        t0 + Duration::from_secs(10),
    );
    assert_eq!(
        within_cooldown,
        Some(RadarUpdate::PreviewUpdated {
            term: "Phoenix".into(),
            speaker: Some("Sam".into()),
            context: "Phoenix needs a sign-off today. Specifically the Phoenix rollout plan."
                .into(),
        })
    );

    // Mention at +26 s (past 25 s cooldown) triggers a fresh alert.
    entries.push(TranscriptEntry {
        speaker: Some(sam_id),
        ..entry(
            MeetingSource::System,
            27_000,
            29_000,
            "ircling back to Phoenix metrics now.",
        )
    });
    let (after_cooldown, _) = detector.step(
        "m2",
        &entries,
        &terms,
        &speakers,
        false,
        t0 + Duration::from_secs(26),
    );
    assert!(matches!(
        after_cooldown,
        Some(RadarUpdate::Triggered(RadarAlert { ref term, ref speaker, via_jev: false, .. }))
            if term == "Phoenix" && speaker.as_deref() == Some("Sam")
    ));
}

#[test]
fn stage_two_jev_throttles_to_15s_caps_60_remote_words_and_honors_opencode_policy_lock() {
    let mut detector = RadarDetector::new();
    let terms = parse_terms_input("Alex, Phoenix");
    let speakers = Speakers::default();
    let t0 = Instant::now();

    let seventy_words = (1..=70)
        .map(|i| format!("w{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    let entries = vec![
        entry(
            MeetingSource::Microphone,
            0,
            1_000,
            "local mic words ignored completely",
        ),
        entry(MeetingSource::System, 1_100, 4_000, &seventy_words),
    ];

    // Policy lock suppresses Stage 2 completely.
    let (s1, s2_locked) = detector.step("m3", &entries, &terms, &speakers, true, t0);
    assert_eq!((s1, s2_locked), (None, None));

    // New remote turn while unlocked emits a 60-word Stage 2 check.
    let mut entries2 = entries;
    entries2.push(entry(
        MeetingSource::System,
        4_100,
        6_000,
        "can someone weigh in on that",
    ));
    let (s1, s2_first) = detector.step(
        "m3",
        &entries2,
        &terms,
        &speakers,
        false,
        t0 + Duration::from_secs(1),
    );
    assert_eq!(s1, None);
    let check = s2_first.expect("Stage 2 check emitted when unlocked");
    assert_eq!(check.excerpt.split_whitespace().count(), JEV_TRAILING_WORDS);
    assert!(!check.excerpt.contains("local"));

    // Another non-matching remote turn 5 s later is throttled (< 15 s).
    entries2.push(entry(
        MeetingSource::System,
        6_100,
        8_000,
        "still talking through the rollout",
    ));
    let (_, s2_throttled) = detector.step(
        "m3",
        &entries2,
        &terms,
        &speakers,
        false,
        t0 + Duration::from_secs(6),
    );
    assert_eq!(s2_throttled, None);

    // At +17 s (>= 15 s since +1 s), Stage 2 is allowed again.
    entries2.push(entry(
        MeetingSource::System,
        18_000,
        20_000,
        "waiting for feedback from engineering",
    ));
    let (_, s2_allowed) = detector.step(
        "m3",
        &entries2,
        &terms,
        &speakers,
        false,
        t0 + Duration::from_secs(17),
    );
    assert!(s2_allowed.is_some());
}

#[test]
fn jev_payload_and_response_parser_gate_on_calibrated_probabilities() {
    let single = JevCheck {
        meeting_id: "m4".into(),
        excerpt: "Could Alec jump in on the Fenix migration?".into(),
        terms: vec!["Phoenix".into()],
        speaker: None,
        context: "Could Alec jump in on the Fenix migration?".into(),
    };
    let body = jev_request_body(&single);
    let parsed_req: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed_req["model"], "jev-1.13");
    assert!(parsed_req["questions"]["which_term"].is_null());

    assert_eq!(
        parse_jev_match(
            br#"{"answers":{"mentioned":{"type":"noul","noul":0.85}}}"#,
            &single.terms
        )
        .as_deref(),
        Some("Phoenix")
    );
    assert_eq!(
        parse_jev_match(
            br#"{"answers":{"mentioned":{"type":"noul","noul":0.52}}}"#,
            &single.terms
        ),
        None
    );

    let multi_terms = vec!["Alex".to_owned(), "Phoenix".to_owned()];
    assert_eq!(
        parse_jev_match(
            br#"{"answers":{"mentioned":{"noul":0.91},"which_term":{"choice":"t1","probabilities":{"t0":0.12,"t1":0.88}}}}"#,
            &multi_terms
        )
        .as_deref(),
        Some("Phoenix")
    );
    assert_eq!(
        parse_jev_match(
            br#"{"answers":{"mentioned":{"noul":0.91},"which_term":{"choice":"t1","probabilities":{"t0":0.49,"t1":0.51}}}}"#,
            &multi_terms
        ),
        None,
        "ambiguous choice below 0.60 stays silent"
    );
}

#[test]
fn playback_mute_requires_active_recording_and_lab_and_clears_when_lab_turns_off() {
    let _guard = MUTE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_playback_muted(false);
    assert!(!playback_muted());

    assert!(request_playback_mute(true, true, true));
    assert!(playback_mute_set());
    assert!(request_playback_mute(true, true, false));
    assert!(!playback_mute_set());

    // Without the lab or without an active recording, mute requests are refused.
    assert!(!request_playback_mute(true, false, true));
    assert!(!playback_mute_set());
    assert!(!request_playback_mute(false, true, true));
    assert!(!playback_mute_set());

    // Turning the lab off clears the switch immediately so re-enabling stays unmuted.
    set_playback_muted(true);
    reconcile_lab(true);
    assert!(playback_mute_set());
    reconcile_lab(false);
    assert!(!playback_mute_set());
    reconcile_lab(true);
    assert!(!playback_mute_set());
}
