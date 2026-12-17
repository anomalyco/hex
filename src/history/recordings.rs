//! Labs › Keep recordings: a dictation saved to History keeps its 16 kHz
//! mono audio as an owner-only 16-bit WAV in `history-audio/<id>.wav`
//! beside the store, so History can transcribe it again with another model.
//!
//! Successful dictations keep audio only while the toggle is on as a capture
//! is handed to the engine ([`Recording::keep`]); a failed or cancelled one
//! keeps its audio for manual Retry whatever the toggle says. The store owns
//! every file: an entry that leaves History (retention, the entry and text
//! caps, Delete, Clear all) loses its file at the next save, and the
//! recordings have their own byte cap, past which the oldest entries keep
//! their text but lose their audio.

use std::fs;
use std::io::{self, BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::time::Duration;

use hound::{SampleFormat, WavSpec, WavWriter};

use super::{HistoryEntry, HistoryRetry};
use crate::console::{self, RemoteModel, RemoteModelApi};
use crate::transcription::models::TranscriptionSelection;
use crate::transcription::remote::RemoteRequest;
use crate::transcription::remote_worker::RemoteWorker;
use crate::transcription::service::{
    AudioClip, AudioError, TranscriptionService, TranscriptionServiceError,
};

/// Every recording together stays under this; about 4.5 hours of audio.
pub const MAX_RECORDING_BYTES: u64 = 512 * 1024 * 1024;
const SAMPLE_RATE: u32 = 16_000;
const DIRECTORY: &str = "history-audio";
/// How long one Transcribe again may run, model load included.
const RETRANSCRIBE_DEADLINE: Duration = Duration::from_secs(10 * 60);

/// One dictation's 16 kHz mono audio, kept for History.
#[derive(Clone, Debug)]
pub struct Recording {
    samples: Vec<f32>,
    /// Whether a successful result keeps it (Labs › Keep recordings). A
    /// recovery-purpose recording is written only by a failure or cancel.
    keep: bool,
}

impl Recording {
    pub(super) fn memory_bytes(&self) -> usize {
        self.samples.capacity() * std::mem::size_of::<f32>()
    }

    pub(super) fn wav_bytes(&self) -> u64 {
        44 + self.samples.len() as u64 * 2
    }

    /// Whether a successful record keeps this audio (Labs › Keep recordings).
    pub fn is_keep(&self) -> bool {
        self.keep
    }

    /// The audio's length at 16 kHz.
    pub fn audio_ms(&self) -> u64 {
        self.samples.len() as u64 * 1_000 / u64::from(SAMPLE_RATE)
    }

    /// A copy of `samples` while Labs › Keep recordings is on; nothing
    /// otherwise, so dictation audio is never kept by default. The platform
    /// submit paths choose keep or recovery through [`Self::for_capture`].
    pub fn keep(samples: &[f32]) -> Option<Self> {
        (crate::labs::keep_recordings() && !samples.is_empty()).then(|| Self {
            samples: samples.to_vec(),
            keep: true,
        })
    }

    /// The clip's audio for a failure or cancellation, whatever Labs › Keep
    /// recordings says. A successful record never writes it.
    pub fn recovery_owned(samples: Vec<f32>) -> Option<Self> {
        (!samples.is_empty()).then_some(Self {
            samples,
            keep: false,
        })
    }

    /// The audio one accepted capture carries while its job runs: Keep
    /// recordings' copy when that lab is on, otherwise the recovery copy a
    /// later failure or cancellation needs while Labs › Replace and recover
    /// dictations is on. Off, a capture copies nothing.
    pub fn for_capture(samples: &[f32]) -> Option<Self> {
        if crate::labs::keep_recordings() {
            Self::keep(samples)
        } else if crate::labs::dictation_recovery() {
            Self::recovery_owned(samples.to_vec())
        } else {
            None
        }
    }

    #[cfg(test)]
    pub fn from_samples(samples: Vec<f32>) -> Self {
        Self {
            samples,
            keep: true,
        }
    }
}

/// The recordings folder beside the history file at `history`.
pub fn directory(history: &Path) -> PathBuf {
    history.with_file_name(DIRECTORY)
}

/// The newest kept recording a person may copy from the menu bar or tray,
/// if Labs › Copy dictation audio (and Keep recordings) is on and the file
/// is still there.
pub fn newest_copyable(history: &super::History) -> Option<PathBuf> {
    crate::labs::copy_dictation_audio()
        .then(|| history.newest_recording(super::now_ms()))
        .flatten()
}

/// Copies the newest kept recording to the clipboard as a file, using the
/// one wording for "nothing to copy" across macOS, Linux, and Windows.
pub fn copy_newest(history: Option<&super::History>) -> anyhow::Result<()> {
    let path = history
        .and_then(newest_copyable)
        .ok_or_else(|| anyhow::anyhow!("no dictation with kept audio is in History"))?;
    copy_to_clipboard(&path)
}

/// Puts `path` on the clipboard as a file, so a paste into an app that takes
/// files (a chat, an agent, Finder or Explorer) attaches it (Labs › Copy
/// dictation audio). This only copies a WAV Keep recordings already wrote; it
/// never stores audio itself.
pub fn copy_to_clipboard(path: &Path) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    scrawl_capture::handoff::copy_file_to_clipboard(path)?;
    #[cfg(target_os = "windows")]
    scrawl_capture::win::clipboard::set_file(path)?;
    #[cfg(target_os = "linux")]
    crate::linux::paste::with_paster(|paster| paster.copy_file_uri(path))
        .map_err(|error| anyhow::anyhow!("{error:#}"))?;
    Ok(())
}

pub(super) fn path(directory: &Path, id: u64) -> PathBuf {
    directory.join(format!("{id}.wav"))
}

/// Entry `entry`'s recording in `directory` ([`directory`]), when it kept one
/// and the file is still there. Labs › Keep recordings is the caller's gate.
pub fn saved(directory: &Path, entry: &HistoryEntry) -> Option<PathBuf> {
    if !entry.has_recording() {
        return None;
    }
    let path = path(directory, entry.id);
    path.is_file().then_some(path)
}

/// Writes 16 kHz mono 16-bit PCM WAV bytes for `samples` into `writer`.
pub(crate) fn write_pcm16_wav<W: io::Write + io::Seek>(
    writer: W,
    samples: &[f32],
) -> io::Result<()> {
    let spec = WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut wav = WavWriter::new(writer, spec).map_err(io::Error::other)?;
    for sample in samples {
        let sample = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
        wav.write_sample(sample).map_err(io::Error::other)?;
    }
    wav.finalize().map_err(io::Error::other)
}

/// Writes entry `id`'s audio atomically and owner-only; returns its size.
pub(super) fn write(directory: &Path, id: u64, recording: &Recording) -> io::Result<u64> {
    fs::create_dir_all(directory)?;
    restrict_directory(directory)?;
    let target = path(directory, id);
    let temporary = target.with_extension("wav.tmp");
    let written = (|| {
        let file = fs::File::create(&temporary)?;
        super::restrict_to_owner(&file)?;
        write_pcm16_wav(BufWriter::new(&file), &recording.samples)?;
        file.sync_all()?;
        drop(file);
        crate::durable::rename_atomic(&temporary, &target)?;
        Ok(fs::metadata(&target)?.len())
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// Deletes every recording below `below` (IDs this store has handed out or
/// read) that `keep` rejects. Higher IDs belong to another process's record
/// still on its way to the file, so they are left alone.
pub(super) fn sweep(directory: &Path, below: u64, keep: impl Fn(u64) -> bool) {
    let Ok(files) = fs::read_dir(directory) else {
        return;
    };
    for file in files.flatten() {
        let name = file.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(id) = name
            .strip_suffix(".wav")
            .or_else(|| name.strip_suffix(".wav.tmp"))
            .and_then(|id| id.parse::<u64>().ok())
        else {
            continue;
        };
        if id < below
            && (name.ends_with(".tmp") || !keep(id))
            && let Err(error) = fs::remove_file(file.path())
        {
            tracing::warn!(%error, id, "could not delete a dictation recording");
        }
    }
}

/// Transcribes the recording at `path` again with `selection`, on a
/// transcription service of its own: it runs on the dictation engine's model
/// when that is the one asked for, yielding to dictation, or loads its own
/// copy for this run. Blocks; call it off the UI thread.
pub fn retranscribe(path: &Path, selection: TranscriptionSelection) -> Result<String, String> {
    let file = fs::File::open(path).map_err(|_| "The recording is gone.".to_string())?;
    let clip = AudioClip::decode_wav(BufReader::new(file)).map_err(|error| match error {
        AudioError::Invalid | AudioError::Unsupported => "The recording could not be read.",
        AudioError::ResourceExhausted => "The recording is too long.",
    })?;
    let (mut service, handle) =
        TranscriptionService::start().map_err(|error| format!("{error:#}"))?;
    let admission = handle
        .admit_audio()
        .ok_or_else(|| "Another transcription is running.".to_string())?;
    let result = handle
        .transcribe(
            selection,
            clip,
            admission,
            crate::transcription::transcript::TimestampLevel::None,
        )
        .map_err(describe)
        .and_then(|job| match job.wait_timeout(RETRANSCRIBE_DEADLINE) {
            Ok(Some(result)) => result.map_err(describe),
            Ok(None) => Err("Transcribing took too long.".into()),
            Err(error) => Err(describe(error)),
        });
    // The worker runs until every sender is gone; the handle holds one, so
    // keeping it would make the shutdown wait forever after the result.
    drop(handle);
    service.shutdown();
    result.map(|transcript| transcript.text.trim().to_string())
}

/// Retries entry audio locally while Labs › Replace and recover dictations
/// is on. Blocks; call it off the UI thread.
pub fn retry_local(path: &Path, selection: TranscriptionSelection) -> Result<String, String> {
    if !crate::labs::dictation_recovery() {
        return Err(
            "Turn on Labs › Replace and recover dictations to retry this recording.".to_string(),
        );
    }
    retranscribe(path, selection)
}

/// Retries entry audio on Console with the provider, model, and variant
/// pinned at capture time. Audio only: the original clipboard text,
/// screenshot, and hotwords were never stored, so none is replayed. Blocks;
/// call it off the UI thread.
pub fn retry_remote(path: &Path, retry: &HistoryRetry) -> Result<String, String> {
    if !crate::labs::dictation_recovery() {
        return Err(
            "Turn on Labs › Replace and recover dictations to retry this recording.".to_string(),
        );
    }
    if !crate::labs::console_dictation() {
        return Err("Turn on Labs › OpenCode Console to retry this recording.".to_string());
    }
    let file = fs::File::open(path).map_err(|_| "The recording is gone.".to_string())?;
    let clip = AudioClip::decode_wav(BufReader::new(file)).map_err(|error| match error {
        AudioError::Invalid | AudioError::Unsupported => "The recording could not be read.",
        AudioError::ResourceExhausted => "The recording is too long.",
    })?;
    let request = console_retry_request(retry, clip.samples)?;
    let console = console::shared()?;
    let mut worker = RemoteWorker::start(console)?;
    let result = worker
        .submit(request)?
        .wait()
        .map(|transcribed| transcribed.text.trim().to_string());
    worker.shutdown();
    result
}

/// The audio-only Console request a History Retry sends: pinned provider,
/// model, and variant, and none of the capture's optional context.
fn console_retry_request(retry: &HistoryRetry, samples: Vec<f32>) -> Result<RemoteRequest, String> {
    let provider = retry
        .provider
        .as_deref()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Choose a Console model before dictating.".to_string())?;
    let model = retry
        .model
        .as_deref()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Choose a Console model before dictating.".to_string())?;
    let api = retry.api.unwrap_or(RemoteModelApi::Chat);
    Ok(RemoteRequest {
        model: RemoteModel {
            provider_key: provider.to_owned(),
            model_id: model.to_owned(),
            name: model.to_owned(),
            api,
            image_input: false,
            variants: Vec::new(),
        },
        variant: (api == RemoteModelApi::Chat)
            .then(|| {
                retry.variant.clone().filter(|variant| {
                    let variant = variant.trim();
                    !variant.is_empty() && !variant.eq_ignore_ascii_case("default")
                })
            })
            .flatten(),
        samples,
        clipboard: None,
        hotwords: None,
        ocr_prompt: None,
        image: None,
    })
}

fn describe(error: TranscriptionServiceError) -> String {
    match error {
        TranscriptionServiceError::QueueFull => "Another transcription is running.".into(),
        TranscriptionServiceError::Unavailable => "Transcription stopped.".into(),
        TranscriptionServiceError::Cancelled => "Transcription was cancelled.".into(),
        TranscriptionServiceError::Timestamps => "The model cannot give these timings.".into(),
        TranscriptionServiceError::Model(error) | TranscriptionServiceError::Inference(error) => {
            error
        }
    }
}

#[cfg(unix)]
fn restrict_directory(directory: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(directory, fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn restrict_directory(_directory: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::models::{CustomModelId, TranscriptionModelId};

    #[test]
    fn newest_copyable_requires_keep_recordings_and_copy_dictation_audio() {
        let directory = std::env::temp_dir().join(format!(
            "hex-copy-newest-{}-{}",
            std::process::id(),
            crate::history::now_ms()
        ));
        let path = directory.join("history.json");
        let store = crate::history::HistoryStore::open(
            path,
            crate::history::HistoryRetention::Week,
            crate::history::now_ms(),
        );
        let history = crate::history::History::new(store);
        let mut labs = crate::app_settings::LabsSettings {
            keep_recordings: true,
            copy_dictation_audio: false,
            ..Default::default()
        };
        crate::labs::apply(&labs);
        history
            .record(crate::history::HistoryDraft {
                kind: crate::history::HistoryKind::Dictation,
                raw_text: "hello".into(),
                final_text: "hello".into(),
                ocr_prompt: None,
                application: None,
                processing: None,
                audio_ms: 1_000,
                inference_ms: 50,
                total_ms: 1_050,
                recording: Some(Recording::from_samples(vec![0.1; 160])),
                model: None,
            })
            .unwrap();
        assert!(
            newest_copyable(&history).is_none(),
            "Keep recordings alone must not enable copying"
        );

        labs.keep_recordings = false;
        labs.copy_dictation_audio = true;
        crate::labs::apply(&labs);
        assert!(
            newest_copyable(&history).is_none(),
            "Copy dictation audio without Keep recordings must not enable copying"
        );
        assert!(
            copy_newest(Some(&history))
                .unwrap_err()
                .to_string()
                .contains("no dictation with kept audio is in History")
        );

        history.flush();
        labs.keep_recordings = true;
        labs.copy_dictation_audio = true;
        crate::labs::apply(&labs);
        assert!(
            newest_copyable(&history).is_some(),
            "both switches on with a kept WAV returns the path"
        );

        crate::labs::apply(&crate::app_settings::LabsSettings::default());
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn transcribe_again_returns_once_the_run_ends() {
        let directory = std::env::temp_dir().join(format!(
            "hex-retranscribe-{}-{}",
            std::process::id(),
            crate::history::now_ms()
        ));
        write(
            &directory,
            1,
            &Recording::from_samples(vec![0.0; SAMPLE_RATE as usize]),
        )
        .unwrap();
        let recording = path(&directory, 1);
        // A model that is not on this computer fails at once, without loading
        // anything; the answer must still come back (#1089).
        let selection = TranscriptionSelection {
            model: TranscriptionModelId::Custom(
                CustomModelId::parse("custom-0000000000000000").unwrap(),
            ),
            language: "en".into(),
        };
        let (sender, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(retranscribe(&recording, selection));
        });
        let answered = answer.recv_timeout(Duration::from_secs(60));
        let _ = fs::remove_dir_all(&directory);
        assert!(
            answered.expect("Transcribe again never answered").is_err(),
            "a missing model cannot transcribe"
        );
    }

    #[test]
    fn console_retry_request_is_audio_only_without_context_or_hotwords() {
        let request = console_retry_request(
            &HistoryRetry::console("opencode", "audio-model", Some("high")),
            vec![0.0],
        )
        .unwrap();
        assert!(request.clipboard.is_none());
        assert!(request.hotwords.is_none());
        assert!(request.ocr_prompt.is_none());
        assert!(request.image.is_none());
        assert_eq!(request.model.api, RemoteModelApi::Chat);
        assert_eq!(request.variant.as_deref(), Some("high"));

        let mut transcription = HistoryRetry::console("opencode", "asr-model", Some("high"));
        transcription.api = Some(RemoteModelApi::Transcription);
        let request = console_retry_request(&transcription, vec![0.0]).unwrap();
        assert_eq!(request.model.api, RemoteModelApi::Transcription);
        assert_eq!(request.model.wire_model(), "asr-model");
        assert!(request.variant.is_none());
        assert!(!request.model.image_input);

        let missing =
            match console_retry_request(&HistoryRetry::console("", "audio-model", None), vec![]) {
                Ok(_) => panic!("a retry without a provider must fail"),
                Err(error) => error,
            };
        assert_eq!(missing, "Choose a Console model before dictating.");
    }

    #[test]
    fn retry_remote_is_blocked_when_console_dictation_lab_is_off() {
        crate::labs::apply(&crate::app_settings::LabsSettings {
            dictation_recovery: true,
            ..Default::default()
        });
        let error = retry_remote(
            Path::new("/nonexistent/recording.wav"),
            &HistoryRetry::console("opencode", "gemini-4-hydrogen", Some("low")),
        )
        .unwrap_err();
        assert_eq!(
            error,
            "Turn on Labs › OpenCode Console to retry this recording."
        );
        crate::labs::apply(&crate::app_settings::LabsSettings::default());
    }

    #[test]
    fn retrying_is_blocked_when_dictation_recovery_lab_is_off() {
        crate::labs::apply(&crate::app_settings::LabsSettings::default());
        let expected = "Turn on Labs › Replace and recover dictations to retry this recording.";
        assert_eq!(
            retry_local(
                Path::new("/nonexistent/recording.wav"),
                TranscriptionSelection::default(),
            )
            .unwrap_err(),
            expected
        );
        assert_eq!(
            retry_remote(
                Path::new("/nonexistent/recording.wav"),
                &HistoryRetry::console("opencode", "gemini-4-hydrogen", Some("low")),
            )
            .unwrap_err(),
            expected
        );
    }
}
