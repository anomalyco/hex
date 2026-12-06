use super::*;
use crate::capture_host::{TimedWord, Timeline};
use std::sync::atomic::{AtomicUsize, Ordering};

fn heard(index: usize) -> HeardPiece {
    HeardPiece {
        text: if index == 0 { "  echo  " } else { " echo " }.into(),
        words: vec![
            TimedWord {
                start_ms: 600,
                end_ms: 900,
                text: "echo".into(),
            },
            TimedWord {
                start_ms: 920,
                end_ms: 1100,
                text: "!".into(),
            },
        ],
        model: Some(TranscriptionModelId::default()),
        ..HeardPiece::default()
    }
}

fn immediate(calls: Arc<Mutex<Vec<Vec<f32>>>>) -> Rolling {
    Rolling::new(
        CancelToken::new(),
        TranscriptionSelection::default(),
        Box::new(move |samples, _| {
            let mut calls = calls.lock().unwrap();
            let index = calls.len();
            calls.push(samples);
            let (send, recv) = mpsc::channel();
            send.send(Some(Ok(heard(index)))).unwrap();
            Ok(recv)
        }),
    )
}

#[test]
fn rolling_pieces_join_exactly_like_batch_with_one_global_lag_correction() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut rolling = immediate(calls.clone());
    let mut samples = vec![0.25; 37 * SAMPLE_RATE as usize + 7];
    samples[11 * SAMPLE_RATE as usize + 1..11 * SAMPLE_RATE as usize + 1601].fill(0.0);
    for block in samples.chunks(937) {
        rolling.push(block);
    }
    let result = rolling.finish(STOP_BUDGET).unwrap();
    let calls = calls.lock().unwrap();
    assert!(calls.len() >= 3);
    assert!(
        calls[..calls.len() - 1]
            .iter()
            .all(|p| (10 * 16000..=WINDOW).contains(&p.len()))
    );
    assert!(calls.iter().all(|p| p.len() <= PIECE_SAMPLES));
    assert_eq!(calls.iter().map(Vec::len).sum::<usize>(), samples.len());
    assert_ne!(
        calls[0].len() % 16,
        0,
        "fixture tests fractional-ms offsets"
    );
    let mut reference = TranscribedPieces::default();
    for (index, piece) in calls.iter().enumerate() {
        reference.append(piece.len(), heard(index));
    }
    let expected = reference.into_transcript(TranscriptionModelId::default());
    assert_eq!(
        serde_json::to_value(&result).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
    assert_eq!(result.text, vec!["echo"; calls.len()].join(" "));
    let lag = crate::capture_host::word_lag(TranscriptionModelId::default()).unwrap();
    let mut offset = 0;
    for (index, piece) in calls.iter().enumerate() {
        assert_eq!(
            result.words[index * 2].t0,
            (offset / 16 + 600 - lag.start_after_pause) as u64
        );
        offset += piece.len() as i64;
    }
}

#[test]
fn short_capture_never_submits_and_uses_the_original_batch() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut rolling = immediate(calls.clone());
    rolling.push(&vec![0.25; WINDOW - 1]);
    assert!(rolling.seal(WINDOW - 1).is_none());
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn failed_preempted_or_disconnected_piece_falls_back_over_the_full_clip() {
    for failure in 0..3 {
        let mut rolling = Rolling::new(
            CancelToken::new(),
            TranscriptionSelection::default(),
            Box::new(move |_, _| {
                let (send, recv) = mpsc::channel();
                match failure {
                    0 => send.send(Some(Err(eyre!("failed")))).unwrap(),
                    1 => send.send(None).unwrap(),
                    _ => {}
                }
                Ok(recv)
            }),
        );
        let full = vec![0.25; WINDOW + 16000];
        rolling.push(&full);
        let finished = Finished(Mutex::new(Some(rolling)));
        let mut fallback_called = false;
        let result = finished
            .complete(
                |_| true,
                || {
                    fallback_called = true;
                    assert_eq!(
                        full.len(),
                        WINDOW + 16000,
                        "fallback still owns every sample"
                    );
                    Ok(Some(TranscriptData {
                        text: "all the original words".into(),
                        ..Default::default()
                    }))
                },
            )
            .unwrap()
            .unwrap();
        assert!(fallback_called);
        assert_eq!(result.text, "all the original words");
    }
}

#[test]
fn cancellation_aborts_queued_work_and_never_submits_the_tail() {
    let (queued, jobs) = mpsc::channel();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let cancel = CancelToken::new();
    let mut rolling = Rolling::new(
        cancel.clone(),
        TranscriptionSelection::default(),
        Box::new(move |_, cancel| {
            count.fetch_add(1, Ordering::SeqCst);
            let (send, recv) = mpsc::channel();
            queued.send((cancel, send)).unwrap();
            Ok(recv)
        }),
    );
    rolling.push(&vec![0.25; WINDOW]);
    cancel.cancel();
    rolling.push(&vec![0.25; WINDOW]);
    drop(rolling);
    let (cancel, reply) = jobs.recv().unwrap();
    assert!(
        cancel.is_cancelled(),
        "engine checks this before invoking the model"
    );
    assert!(
        reply.send(Some(Ok(heard(0)))).is_err(),
        "no worker waiting or leaked"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn stalled_request_has_one_slot_and_cannot_block_or_drop_recorded_samples() {
    let (queued, jobs) = mpsc::channel();
    let mut rolling = Rolling::new(
        CancelToken::new(),
        TranscriptionSelection::default(),
        Box::new(move |_, cancel| {
            let (send, recv) = mpsc::channel();
            queued.send((cancel, send)).unwrap();
            Ok(recv)
        }),
    );
    // Holding the sender without replying would deadlock a blocking feeder.
    let samples = vec![0.25; WINDOW * 5];
    rolling.push(&samples);
    assert!(rolling.failed);
    assert!(rolling.samples.is_empty());
    let pending: Vec<_> = jobs.try_iter().collect();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].0.is_cancelled());
    assert!(rolling.seal(samples.len()).is_none());
    assert_eq!(
        samples.len(),
        WINDOW * 5,
        "authoritative audio is untouched"
    );
}

#[test]
fn stop_timeout_cancels_the_request_without_a_waiting_thread() {
    let (queued, jobs) = mpsc::channel();
    let mut rolling = Rolling::new(
        CancelToken::new(),
        TranscriptionSelection::default(),
        Box::new(move |_, cancel| {
            let (send, recv) = mpsc::channel();
            queued.send((cancel, send)).unwrap();
            Ok(recv)
        }),
    );
    rolling.push(&vec![0.25; WINDOW]);
    assert!(rolling.finish(Duration::ZERO).is_none());
    let (cancel, reply) = jobs.recv().unwrap();
    assert!(cancel.is_cancelled());
    assert!(reply.send(Some(Ok(heard(0)))).is_err());
}

#[test]
fn trimming_submitted_audio_or_a_tiny_tail_uses_full_batch() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut rolling = immediate(calls.clone());
    rolling.push(&vec![0.25; WINDOW]);
    assert!(rolling.seal(1).is_none());

    let mut rolling = immediate(calls);
    rolling.push(&vec![0.25; WINDOW]);
    assert!(
        rolling.finish(STOP_BUDGET).is_none(),
        "50 ms tail is not independently decoded"
    );
}

#[test]
fn timeline_leading_silence_gaps_and_rate_reopen_match_wav_sample_for_sample() {
    use crate::audio::CaptureInstant;
    let dir = std::env::temp_dir().join(format!("hex-rolling-clock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("audio.wav");
    let calls = Arc::new(Mutex::new(Vec::new()));
    let at = |ms: u64| CaptureInstant::from_nanos(ms * 1_000_000);
    let mut timeline = Timeline::new(at(0), path);
    timeline.test_rolling(immediate(calls.clone()));
    timeline.push(&vec![0.25; 16 * 16000], 16000, at(16500));
    timeline.gap(at(16500), at(19500));
    timeline.push(&vec![0.125; 17 * 48000], 48000, at(36500));
    let (_, words) = timeline.finish_with_words(at(36500), None);
    drop(words);
    let mut wav = hound::WavReader::open(dir.join(scrawl_capture::recover::PARTIAL_AUDIO)).unwrap();
    let saved: Vec<f32> = wav
        .samples::<i16>()
        .map(|s| f32::from(s.unwrap()) / 32768.0)
        .collect();
    let calls = calls.lock().unwrap();
    assert!(calls.len() >= 2);
    let rolling: Vec<f32> = calls.iter().flatten().copied().collect();
    assert_eq!(rolling, saved[..rolling.len()]);
    assert!(
        saved[..8000].iter().all(|s| *s == 0.0),
        "leading silence uses capture clock"
    );
    assert!(
        saved[16500 * 16..19500 * 16].iter().all(|s| *s == 0.0),
        "reopen gap retained"
    );
    drop(wav);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn model_selection_change_discards_completed_words_before_fallback() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut rolling = immediate(calls.clone());
    rolling.push(&vec![0.25; WINDOW + 16000]);
    let finished = Finished(Mutex::new(Some(rolling)));
    let result = finished
        .complete(
            |_| false,
            || {
                Ok(Some(TranscriptData {
                    text: "replacement model".into(),
                    ..Default::default()
                }))
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(result.text, "replacement model");
    assert_eq!(
        calls.lock().unwrap().len(),
        1,
        "no tail on the obsolete selection"
    );
}

#[test]
fn stalled_asr_leaves_the_entire_wav_intact() {
    use crate::audio::CaptureInstant;
    let dir = std::env::temp_dir().join(format!("hex-rolling-backpressure-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (queued, jobs) = mpsc::channel();
    let rolling = Rolling::new(
        CancelToken::new(),
        TranscriptionSelection::default(),
        Box::new(move |_, cancel| {
            let (send, recv) = mpsc::channel();
            queued.send((cancel, send)).unwrap();
            Ok(recv)
        }),
    );
    let mut timeline = Timeline::new(CaptureInstant::from_nanos(0), dir.join("audio.wav"));
    timeline.test_rolling(rolling);
    let samples = vec![0.25; 60 * 16000];
    let end = CaptureInstant::from_nanos(60_000_000_000);
    timeline.push(&samples, 16000, end);
    let (_, words) = timeline.finish_with_words(end, None);
    assert!(words.is_none(), "full batch is selected");
    let pending: Vec<_> = jobs.try_iter().collect();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].0.is_cancelled());
    let mut wav = hound::WavReader::open(dir.join(scrawl_capture::recover::PARTIAL_AUDIO)).unwrap();
    let saved: Vec<_> = wav.samples::<i16>().map(Result::unwrap).collect();
    assert_eq!(
        saved,
        samples
            .iter()
            .copied()
            .map(scrawl_capture::audio::pcm16)
            .collect::<Vec<_>>()
    );
    drop(wav);
    std::fs::remove_dir_all(dir).unwrap();
}
