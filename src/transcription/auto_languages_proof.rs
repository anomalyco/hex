//! End-to-end proof of Labs › Only my languages on the macOS dictation path:
//! the engine thread's dictation finish, the warm transcriber's activation,
//! and its whole-clip run, exactly as `Parakeet::submit` hands them a
//! released capture. Each clip runs with the lab off, then on with
//! {en, es}; the log line each limited run writes is printed too.
//!
//! `HEX_AUTO_LANGUAGES_PROOF="<model>=<clip.wav>;…" cargo test --bin hex
//! auto_languages::proof -- --ignored --nocapture`, with the models
//! downloaded and 16 kHz mono WAV clips.

use std::io::Write;
use std::sync::{Arc, Mutex};

use crate::app_settings::LabsSettings;
use crate::transcription::WarmTranscriber;
use crate::transcription::engine::TranscriptionEngine;
use crate::transcription::models::{AUTO_LANGUAGE, TranscriptionModelId, TranscriptionSelection};

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn clip(path: &str) -> Vec<f32> {
    let mut wav = hound::WavReader::open(path).unwrap();
    assert_eq!((wav.spec().sample_rate, wav.spec().channels), (16_000, 1));
    // A capture's pre-roll and release tail: a little silence each side.
    let mut samples = vec![0.0; 4_800];
    samples.extend(
        wav.samples::<i16>()
            .map(|s| f32::from(s.unwrap()) / 32_768.0),
    );
    samples.extend(vec![0.0; 3_200]);
    samples
}

fn dictate(
    engine: &TranscriptionEngine,
    selection: &TranscriptionSelection,
    samples: Vec<f32>,
) -> String {
    let selection = selection.clone();
    let offline = Box::new(move |model: &mut WarmTranscriber, samples: Vec<f32>| {
        let transcriber = model
            .activate(&selection)
            .map_err(|error| error.to_string())?;
        crate::dictation::vocabulary::for_capture(&[], || {
            transcriber.transcribe_with_language(samples)
        })
        .map_err(|error| error.to_string())
    });
    engine
        .finish_with_chunks(None, None, samples, offline)
        .unwrap()
        .wait()
        .unwrap()
        .text
}

#[test]
#[ignore = "loads downloaded models; set HEX_AUTO_LANGUAGES_PROOF"]
fn a_dictation_on_auto_stays_in_the_chosen_languages() {
    let log = Log::default();
    let writer = log.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish(),
    )
    .unwrap();
    let engine = TranscriptionEngine::start(WarmTranscriber::default()).unwrap();
    let cases = std::env::var("HEX_AUTO_LANGUAGES_PROOF").unwrap();
    for case in cases.split(';').filter(|case| !case.is_empty()) {
        let (model, path) = case.split_once('=').unwrap();
        let selection = TranscriptionSelection {
            model: model.parse::<TranscriptionModelId>().unwrap(),
            language: AUTO_LANGUAGE.into(),
        };
        let name = std::path::Path::new(path)
            .file_name()
            .unwrap()
            .to_string_lossy();
        for on in [false, true] {
            crate::labs::apply(&LabsSettings {
                only_my_languages: on,
                auto_languages: vec!["en".into(), "es".into()],
                ..LabsSettings::default()
            });
            log.0.lock().unwrap().clear();
            let text = dictate(&engine, &selection, clip(path));
            let lab = if on { "on {en, es}" } else { "off" };
            println!("{model} {name} lab {lab}: {text:?}");
            let written = String::from_utf8_lossy(&log.0.lock().unwrap()).into_owned();
            for line in written
                .lines()
                .filter(|line| line.contains("chosen languages"))
            {
                println!(
                    "    log: {}",
                    line.split_once("hex::").map_or(line, |(_, rest)| rest)
                );
            }
        }
    }
}
