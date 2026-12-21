use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use super::live::*;
use super::*;
use crate::accessibility::tree::{Node, Snapshot};
use crate::meeting::NO_AUDIO_YET;
use crate::meeting::speakers::SpeakerName;
use crate::meeting::speakers::adapter::{AppParticipantId, Observation, ObservedParticipant};
use crate::meeting::speakers::reader::{CaptureClock, Wait};
use crate::meeting::speakers::registry::CallApp;
use crate::meeting::transcript::FloorTransitions;

fn folder(name: &str) -> std::path::PathBuf {
    let folder =
        std::env::temp_dir().join(format!("hex-speaker-watch-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// A clock whose recording has audio from `first_audio_us` on, with the
/// lab on, and the end that stops it.
fn clock(first_audio_us: u64) -> (Sender<()>, Clock, Arc<AtomicU64>) {
    let (stop, stopped) = mpsc::channel();
    let first_audio = Arc::new(AtomicU64::new(first_audio_us));
    let clock = Clock {
        capture: Instant::now(),
        first_audio: first_audio.clone(),
        stopped,
        reading: || true,
    };
    (stop, clock, first_audio)
}

/// An invented call app that always shows Alice speaking.
fn alice_speaking(_: &Snapshot) -> Observation {
    let id = AppParticipantId::parse("U0002ALICE").unwrap();
    Observation::Active {
        roster: vec![ObservedParticipant {
            id: id.clone(),
            name: SpeakerName::parse("Alice"),
            is_local: false,
        }],
        floor: Some(id),
        local_speaking: false,
    }
}

fn a_window() -> Snapshot {
    Snapshot {
        windows: vec![Node::default()],
        ..Default::default()
    }
}

#[test]
fn the_clock_counts_from_the_first_audio_and_waits_for_it() {
    // Audio first arrived a day into the capture clock, which no test
    // reaches: time has not started.
    let (_stop, late, _) = clock(86_400_000_000);
    assert_eq!(late.now_ms(), 0);

    let (_stop, mut waiting, first_audio) = clock(NO_AUDIO_YET);
    assert_eq!(waiting.now_ms(), 0);
    let arrives = thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        first_audio.store(0, Ordering::Relaxed);
    });
    // The wait is over only once there is audio to count from.
    let asked = Instant::now();
    assert_eq!(waiting.wait(0), Wait::Elapsed);
    assert!(asked.elapsed() >= Duration::from_millis(100));
    assert!(waiting.now_ms() >= 100);
    arrives.join().unwrap();
}

#[test]
fn the_clock_stops_with_the_recording_or_the_lab() {
    let (stop, mut running, _) = clock(0);
    assert_eq!(running.wait(0), Wait::Elapsed);
    drop(stop);
    // At once, however long was asked for, and before the first audio too.
    let asked = Instant::now();
    assert_eq!(running.wait(60_000), Wait::Stopped);
    assert!(asked.elapsed() < Duration::from_secs(5));
    let (stop, mut silent, _) = clock(NO_AUDIO_YET);
    drop(stop);
    assert_eq!(silent.wait(0), Wait::Stopped);

    // Labs › Speaker names turned off while recording.
    let (_stop, mut off, _) = clock(0);
    off.reading = || false;
    assert_eq!(off.wait(0), Wait::Stopped);
    assert_eq!(off.pause(0), Wait::Stopped);
}

#[test]
fn only_a_call_app_hex_can_read_gets_a_reader() {
    let slack = readable("com.tinyspeck.slackmacgap").unwrap();
    assert_eq!(slack.bundle_id, "com.tinyspeck.slackmacgap");
    assert_eq!(slack.app, CallApp::Bundle("com.tinyspeck.slackmacgap"));
    // Blood Slack folds to Slack's canonical bundle ID; on macOS the AX reader
    // targets only Electron Slack's bundle ID and degrades to NoCallWindow when
    // Blood Slack is in the huddle.
    let blood_slack = readable("anomaly.blood-slack").unwrap();
    assert_eq!(blood_slack.bundle_id, "com.tinyspeck.slackmacgap");
    assert_eq!(
        blood_slack.app,
        CallApp::Bundle("com.tinyspeck.slackmacgap")
    );
    assert_eq!(
        blood_slack
            .adapter
            .observe(&crate::accessibility::tree::Snapshot::default()),
        crate::meeting::speakers::adapter::Observation::NoCallWindow
    );
    for other in [
        "us.zoom.xos",
        "com.google.Chrome",
        "invalid.hex.no-such-call-app",
        "",
    ] {
        assert!(readable(other).is_none(), "{other}");
    }
    // With the lab off: no thread, whatever the call app.
    let (_stop, clock, first_audio) = clock(0);
    let reader = SpeakerReader::start_when(
        &folder("gate"),
        Some("com.tinyspeck.slackmacgap"),
        clock.capture,
        first_audio,
        FloorTransitions::default(),
        || false,
    );
    assert!(reader.is_none());
    assert!(!folder("gate").join("speakers.ndjson").exists());
}

#[test]
fn a_reader_saves_what_it_sees_and_dropping_it_stops_and_joins_it() {
    let folder = folder("thread");
    let file = folder.join("speakers.ndjson");
    let (_, clock, _) = clock(0);
    let directory = folder.clone();
    let reader = SpeakerReader::spawn(
        |stopped| Clock { stopped, ..clock },
        move |mut clock| read(&directory, &alice_speaking, a_window, &mut clock),
    )
    .unwrap();

    // The first look is made at once.
    let asked = Instant::now();
    while !file.exists() && asked.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(10));
    }
    let saved = fs::read_to_string(&file).unwrap();
    assert!(
        saved.starts_with(
            r#"{"kind":"participant","key":"p1","name":"Alice","is_local":false,"at_ms":"#
        ),
        "{saved}"
    );
    assert!(saved.contains(r#""kind":"floor""#) && saved.contains(r#""holder":"p1""#));
    assert!(!saved.contains("U0002ALICE"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // Dropped mid-rest: the drop does not wait the rest out, the thread is
    // gone when it returns, and nothing is written after it.
    let asked = Instant::now();
    drop(reader);
    assert!(asked.elapsed() < Duration::from_secs(5));
    let after = fs::read_to_string(&file).unwrap();
    thread::sleep(Duration::from_millis(600));
    assert_eq!(fs::read_to_string(&file).unwrap(), after);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn floor_transitions_publish_sustained_remote_switches_and_ignore_rapid_flicker() {
    use crate::meeting::speakers::evidence::{Evidence, Participant, ParticipantKey};
    use crate::meeting::speakers::reader::PollState;

    let folder = folder("transitions");
    // Missing speakers.ndjson degrades cleanly to an empty transition list.
    assert!(floor_transitions(&folder).is_empty());

    let local_id = AppParticipantId::parse("U0001LOCAL").unwrap();
    let alice_id = AppParticipantId::parse("U0002ALICE").unwrap();
    let bob_id = AppParticipantId::parse("U0003BOB").unwrap();
    let roster = vec![
        ObservedParticipant {
            id: local_id.clone(),
            name: SpeakerName::parse("Ana"),
            is_local: true,
        },
        ObservedParticipant {
            id: alice_id.clone(),
            name: SpeakerName::parse("Alice"),
            is_local: false,
        },
        ObservedParticipant {
            id: bob_id.clone(),
            name: SpeakerName::parse("Bob"),
            is_local: false,
        },
    ];

    // Script 100 ms leaf observations:
    // - 0..3,400 ms: Alice holds the floor
    // - 3,500..4,000 ms (500 ms < 800 ms): Bob flickers briefly, then Alice resumes
    // - 4,100..6,400 ms: Alice continues holding
    // - 6,500..6,800 ms: local user speaks alone (no remote transition)
    // - 6,900..8,500 ms (>= 800 ms): Bob takes and holds the floor -> emits 6,900 ms
    let mut state = PollState::continuing(&[]);
    let mut tracker = FloorTransitionTracker::continuing(&[]);
    let live_queue = FloorTransitions::default();
    for step in 0..=85_u64 {
        let at_ms = step * 100;
        let holder = if at_ms <= 3_400 || (4_100..=6_400).contains(&at_ms) {
            Some(alice_id.clone())
        } else if (3_500..=4_000).contains(&at_ms) || at_ms >= 6_900 {
            Some(bob_id.clone())
        } else {
            Some(local_id.clone())
        };
        let obs = Observation::Active {
            roster: roster.clone(),
            floor: holder,
            local_speaking: (6_500..=6_800).contains(&at_ms),
        };
        let emitted = state.observe_timed(at_ms, 5, obs).evidence;
        if !emitted.is_empty() {
            crate::meeting::speakers::evidence::append(&folder, &emitted).unwrap();
            tracker.observe(&emitted, |switch_ms| live_queue.push_ms(switch_ms));
        }
    }

    let mut live = Vec::new();
    while let Some(ms) = live_queue.pop_ms() {
        live.push(ms);
    }
    assert_eq!(live, vec![6_900]);
    assert_eq!(floor_transitions(&folder), vec![6_900]);

    // A slow/untrusted poll (`took_ms > MAX_LOOK_MS`) mid-blip never confirms a switch.
    let mut untrusted_tracker = FloorTransitionTracker::default();
    let mut seen = Vec::new();
    let p1 = ParticipantKey::next(&[]);
    let p2 = p1.following();
    untrusted_tracker.observe(
        &[
            Evidence::Participant(Participant {
                key: p1,
                name: SpeakerName::parse("Alice"),
                is_local: false,
                at_ms: 0,
            }),
            Evidence::Participant(Participant {
                key: p2,
                name: SpeakerName::parse("Bob"),
                is_local: false,
                at_ms: 0,
            }),
            Evidence::Floor {
                at_ms: 0,
                holder: Some(p1),
                local_speaking: false,
                took_ms: 0,
            },
            Evidence::Floor {
                at_ms: 1_000,
                holder: Some(p1),
                local_speaking: false,
                took_ms: 0,
            },
            Evidence::Floor {
                at_ms: 3_000,
                holder: Some(p2),
                local_speaking: false,
                took_ms: 0,
            },
            Evidence::Floor {
                at_ms: 3_900,
                holder: Some(p2),
                local_speaking: false,
                took_ms: 750,
            },
            Evidence::Floor {
                at_ms: 4_200,
                holder: Some(p1),
                local_speaking: false,
                took_ms: 0,
            },
        ],
        |ms| seen.push(ms),
    );
    assert!(seen.is_empty());

    fs::remove_dir_all(folder).unwrap();
}
