use std::fs;
use std::io::Write;
use std::time::Instant;

use super::tests::{folder, looks, manifest, write_synthetic_embedder_onnx};
use super::{LiveNames, LiveTable};
use crate::meeting::Labels;
use crate::meeting::speakers::SpeakerName;
use crate::meeting::speakers::campplus::INFERRED_WINDOWS;
use crate::meeting::speakers::evidence::{self, Correction, Evidence, Participant, ParticipantKey};
use crate::meeting::{MeetingSource, TranscriptEntry};

const CAROL: u32 = 1;
const ALICE: u32 = 2;
const BOB: u32 = 3;

fn key(n: u32) -> ParticipantKey {
    ParticipantKey::numbered(n)
}

fn person(n: u32, name: &str, is_local: bool) -> Evidence {
    Evidence::Participant(Participant {
        key: key(n),
        name: SpeakerName::parse(name),
        is_local,
        at_ms: 0,
    })
}

fn line(source: MeetingSource, start_ms: u64, end_ms: u64, text: &str) -> TranscriptEntry {
    TranscriptEntry::new(source, start_ms, end_ms, text)
}

fn write_pcm16_wav(path: &std::path::Path, total_ms: u64, spans: &[(u64, u64, u32)]) {
    let total_samples = (total_ms as usize) * 16;
    let mut pcm = vec![0_i16; total_samples];
    for &(start_ms, end_ms, who) in spans {
        let s_idx = (start_ms as usize * 16).min(total_samples);
        let e_idx = (end_ms as usize * 16).min(total_samples);
        let (center_hz, swing_hz, mod_hz) = if who == ALICE {
            (230.0_f32, 75.0_f32, 5.5_f32)
        } else {
            (2_300.0_f32, 550.0_f32, 6.5_f32)
        };
        let mut phase = 0.0_f32;
        for (k, slot) in pcm[s_idx..e_idx].iter_mut().enumerate() {
            let t = k as f32 / 16_000.0;
            let inst_hz = center_hz + swing_hz * (2.0 * std::f32::consts::PI * mod_hz * t).sin();
            phase += 2.0 * std::f32::consts::PI * inst_hz / 16_000.0;
            let v = 0.25 * phase.sin() + 0.10 * (2.0 * phase).sin();
            *slot = (v * 32_767.0) as i16;
        }
    }
    let data_bytes = (total_samples * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&16_000_u32.to_le_bytes());
    wav.extend_from_slice(&32_000_u32.to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in pcm {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    fs::write(path, wav).unwrap();
}

#[test]
fn live_names_scales_incrementally_across_20k_floor_events_and_1000_turns() {
    let folder = folder("scale-20k");
    let onnx_path = folder.join("synth_campplus.onnx");
    write_synthetic_embedder_onnx(&onnx_path);

    let mut cursor_ms = 1_000_u64;
    let mut entries = Vec::with_capacity(1_005);
    let mut wav_spans = Vec::with_capacity(810);
    let mut floor_marks: Vec<(u64, u64, u32)> = Vec::with_capacity(900);

    for idx in 0..1_000_usize {
        if idx % 5 == 0 {
            let s = cursor_ms;
            let e = s + 1_600;
            entries.push(line(
                MeetingSource::Microphone,
                s,
                e,
                "Checking the release status on our side.",
            ));
            floor_marks.push((s + 500, e + 500, CAROL));
            cursor_ms = e + 700;
        } else {
            let who = if (idx / 2) % 2 == 0 { ALICE } else { BOB };
            let unnamed = idx % 8 == 3;
            let dur = if unnamed { 2_300 } else { 1_650 };
            let s = cursor_ms;
            let e = s + dur;
            entries.push(line(
                MeetingSource::System,
                s,
                e,
                "Status update on the release branch and deployment schedule today.",
            ));
            if !unnamed || idx % 16 == 3 {
                wav_spans.push((s, e, who));
            }
            if !unnamed {
                floor_marks.push((s + 500, e + 500, who));
            }
            cursor_ms = e + 700;
        }
    }
    for step in 0..5_u64 {
        let base = cursor_ms + step * 3_000;
        let who = if step % 2 == 0 { ALICE } else { BOB };
        wav_spans.push((base, base + 2_300, who));
    }
    let total_ms = cursor_ms + 25_000;
    write_pcm16_wav(&folder.join("system.wav"), total_ms, &wav_spans);

    let mut initial_ev = vec![
        person(CAROL, "Carol", true),
        person(ALICE, "Alice", false),
        person(BOB, "Bob", false),
    ];
    let step_ns = (cursor_ms * 1_000) / 20_000;
    let mut fm_cursor = 0usize;
    for i in 0..20_000_u64 {
        let at_ms = (i * step_ns) / 1_000;
        while fm_cursor < floor_marks.len() && floor_marks[fm_cursor].1 < at_ms {
            fm_cursor += 1;
        }
        let holder = floor_marks
            .get(fm_cursor)
            .filter(|&&(s, e, _)| at_ms >= s && at_ms <= e)
            .map(|&(_, _, who)| key(who));
        initial_ev.push(Evidence::Floor {
            at_ms,
            holder,
            local_speaking: holder == Some(key(CAROL)),
            took_ms: if i % 500 == 250 { 450 } else { 8 },
        });
    }
    evidence::append(&folder, &initial_ev).unwrap();

    let table = LiveTable::default();
    let mut live = LiveNames::handing_to(table.clone());

    let t_cold = Instant::now();
    let named0 = live.name_timed_with_model(&folder, entries.clone(), &[], Some(&onnx_path));
    let cold_ms = t_cold.elapsed().as_secs_f64() * 1_000.0;
    let speakers = table.take().expect("initial speaker table published");
    assert_eq!(speakers.0.len(), 2);
    let initial_named = named0.iter().filter(|e| e.speaker.is_some()).count();
    assert!(
        initial_named >= 740,
        "both floor and voiceprint turns must be named (got {initial_named})"
    );

    let mut refresh_times = Vec::new();
    let mut latest = named0;
    for step in 0..5_u64 {
        let base = cursor_ms + step * 3_000;
        let who = if step % 2 == 0 { ALICE } else { BOB };
        let new_polls: Vec<Evidence> = (0..25_u64)
            .map(|p| {
                let at_ms = base + p * 120;
                let in_turn = at_ms >= base + 500 && at_ms <= base + 2_500;
                Evidence::Floor {
                    at_ms,
                    holder: in_turn.then_some(key(who)),
                    local_speaking: false,
                    took_ms: 8,
                }
            })
            .collect();
        evidence::append(&folder, &new_polls).unwrap();
        entries.push(line(
            MeetingSource::System,
            base,
            base + 2_300,
            "Additional update from the live rolling transcription chunk.",
        ));

        let t0 = Instant::now();
        latest = live.name_timed_with_model(&folder, entries.clone(), &[], Some(&onnx_path));
        let tmp = folder.join("transcript.rolling.ndjson.tmp");
        let mut f = std::io::BufWriter::new(fs::File::create(&tmp).unwrap());
        for entry in &latest {
            serde_json::to_writer(&mut f, entry).unwrap();
            f.write_all(b"\n").unwrap();
        }
        f.flush().unwrap();
        fs::rename(&tmp, folder.join("transcript.rolling.ndjson")).unwrap();
        refresh_times.push(t0.elapsed().as_secs_f64() * 1_000.0);
    }

    let mean_refresh_ms = refresh_times.iter().sum::<f64>() / refresh_times.len() as f64;
    // Incremental delta refreshes must stay far below the ~3 s chunk budget
    // and a small fraction of the cold full-meeting pass on any machine.
    assert!(
        mean_refresh_ms < 2_500.0 && mean_refresh_ms < cold_ms * 0.20,
        "incremental refresh regressed: cold_ms={cold_ms:.2}, mean_refresh_ms={mean_refresh_ms:.2}"
    );
    assert_eq!(
        latest.iter().filter(|e| e.speaker.is_some()).count(),
        initial_named + 5
    );

    // Atomic correction on a 20,000-line file resets the tail reader and updates live names.
    evidence::correct(
        &folder,
        Correction::Named {
            key: key(ALICE),
            name: SpeakerName::parse("Alicia").unwrap(),
        },
    )
    .unwrap();
    let corrected = live.name_timed_with_model(&folder, entries.clone(), &[], Some(&onnx_path));
    let updated_speakers = table.take().expect("renamed speaker table published");
    let labels = Labels::by_track(&updated_speakers);
    assert!(
        corrected.iter().any(|e| labels.of(e).as_str() == "Alicia")
            && !corrected.iter().any(|e| labels.of(e).as_str() == "Alice")
    );

    let (warm, cold) = final_windows(&folder, &onnx_path, &entries, updated_speakers, live);
    assert!(cold > 0);
    assert_eq!(warm, 0, "Stop re-analyzed settled audio");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn stop_only_analyzes_changed_incomplete_and_new_turns() {
    let folder = folder("changed-turns");
    let model = folder.join("synth_campplus.onnx");
    write_synthetic_embedder_onnx(&model);
    let wav = folder.join("system.wav");
    let spans: Vec<_> = (0..10_u64)
        .map(|i| {
            let start = 1_000 + i * 6_000;
            let who = if i % 2 == 0 { ALICE } else { BOB };
            (start, start + 2_400, who)
        })
        .collect();
    let evidence = looks(60_000, |at| {
        spans
            .iter()
            .find_map(|&(s, e, who)| (s + 500..=e + 1_000).contains(&at).then_some(who))
    });
    evidence::append(&folder, &evidence).unwrap();
    let mut entries: Vec<_> = spans
        .iter()
        .map(|&(s, e, _)| line(MeetingSource::System, s, e, "A solo turn."))
        .collect();
    // Nine turns seen live. The last is still being written to the WAV.
    write_pcm16_wav(&wav, spans[8].1 - 500, &spans);
    let mut live = LiveNames::default();
    live.name_timed_with_model(&folder, entries[..9].to_vec(), &[], Some(&model));

    // A revised boundary, the rest of the ninth turn and one new turn.
    entries[2].start_ms += 200;
    write_pcm16_wav(&wav, 60_000, &spans);
    let (warm, cold) = final_windows(&folder, &model, &entries, Default::default(), live);
    assert_eq!(cold, 10);
    assert_eq!(warm, 3);
    fs::remove_dir_all(folder).unwrap();
}

/// Compare Stop to an independent pass over the same audio and evidence,
/// including the identities behind the labels, not just the number of names.
fn final_windows(
    folder: &std::path::Path,
    model: &std::path::Path,
    entries: &[TranscriptEntry],
    speakers: super::Speakers,
    live: LiveNames,
) -> (usize, usize) {
    let finalize = |carry| {
        let mut meeting = manifest("speaker-scale");
        meeting.speakers = speakers.clone();
        let before = INFERRED_WINDOWS.get();
        let started = Instant::now();
        let lines = super::name_transcript_timed_with_model(
            folder,
            &mut meeting,
            entries.to_vec(),
            &[],
            Some(model),
            carry,
        );
        let elapsed = started.elapsed();
        let windows = INFERRED_WINDOWS.get() - before;
        eprintln!("final speaker pass: {windows} model windows in {elapsed:?}");
        (lines, meeting.speakers, windows)
    };
    // Exercise the actual transfer off the rolling worker, with no pending audio.
    let worker =
        crate::meeting::transcript::Rolling::start(folder.to_owned(), Default::default(), live);
    let (_, carry) = worker.finish().unwrap();
    let (warm, warm_table, warm_windows) = finalize(Some(carry));
    let (cold, cold_table, cold_windows) = finalize(None);
    assert_eq!(warm_table, cold_table);
    assert_eq!(warm, cold);
    (warm_windows, cold_windows)
}
