//! Process-local CPU retry for a GPU whole-clip decode that returns empty text
//! on audio with detector-confirmed speech (#3900).
//!
//! A GPU can succeed with no text where the CPU decodes the same clip. The
//! speech detector must positively confirm speech first, so silence, unknown
//! detector answers, non-empty results, and CPU decodes never trigger a retry.
//! The CPU model replaces the GPU model only when the retry produces text.

use color_eyre::eyre::Result;

use crate::transcription::Heard;
use crate::transcription::transcript::Transcript;

/// A whole-clip decode result whose text can be checked for emptiness.
pub(crate) trait DecodedText {
    fn has_text(&self) -> bool;
}

impl DecodedText for Heard {
    fn has_text(&self) -> bool {
        !self.text.trim().is_empty()
    }
}

impl DecodedText for Transcript {
    fn has_text(&self) -> bool {
        !self.text.trim().is_empty()
    }
}

/// Outcome of checking one whole-clip decode for an empty GPU result.
pub(crate) struct EmptyRetry<T> {
    pub(crate) value: T,
    /// The CPU model replaced the GPU model in place.
    pub(crate) installed_cpu: bool,
    /// A confirmed-speech empty GPU result started a CPU retry.
    pub(crate) attempted: bool,
}

impl<T> EmptyRetry<T> {
    fn unchanged(value: T) -> Self {
        Self {
            value,
            installed_cpu: false,
            attempted: false,
        }
    }
}

/// Whether the detector positively confirmed speech in non-digital-silence
/// audio. Unavailable and silent verdicts are not confirmation.
fn confirmed_speech(samples: &[f32]) -> bool {
    use crate::transcription::speech_detector::{contains_speech, holds_no_speech};

    !holds_no_speech(samples) && contains_speech(samples) == Some(true)
}

/// Retries an empty GPU decode on a fresh CPU model when the detector
/// positively confirmed speech. Every other result is returned untouched.
/// The swap happens only when the CPU retry produces text; a failed or empty
/// CPU retry leaves the original model in place. There is at most one retry.
pub(crate) fn retry_empty_gpu_decode<M, T: DecodedText>(
    model: &mut M,
    on_gpu: bool,
    samples: &[f32],
    first: T,
    mut decode: impl FnMut(&mut M) -> Result<T>,
    load_cpu: impl FnOnce(&M) -> Result<M>,
) -> Result<EmptyRetry<T>> {
    if !on_gpu || first.has_text() || !confirmed_speech(samples) {
        return Ok(EmptyRetry::unchanged(first));
    }
    let mut cpu = load_cpu(&*model)?;
    let retried = decode(&mut cpu)?;
    if !retried.has_text() {
        return Ok(EmptyRetry {
            value: retried,
            installed_cpu: false,
            attempted: true,
        });
    }
    *model = cpu;
    Ok(EmptyRetry {
        value: retried,
        installed_cpu: true,
        attempted: true,
    })
}

#[cfg(test)]
mod tests {
    use color_eyre::eyre::eyre;

    use super::*;
    use crate::transcription::speech_detector::override_for_test;

    #[derive(Debug, PartialEq, Eq)]
    struct FakeModel {
        backend: &'static str,
    }

    fn fake_cpu(model: &FakeModel) -> Result<FakeModel> {
        assert_eq!(model.backend, "gpu", "only a GPU model is replaced");
        Ok(FakeModel { backend: "cpu" })
    }

    fn speech() -> Vec<f32> {
        vec![0.25; 16_000]
    }

    #[test]
    fn empty_gpu_decode_of_confirmed_speech_retries_once_on_cpu_and_installs_it() {
        let _speech = override_for_test(Some(true));
        let samples = speech();
        let mut model = FakeModel { backend: "gpu" };
        let mut calls = Vec::new();
        let mut decode = |model: &mut FakeModel| -> Result<Heard> {
            calls.push(model.backend);
            Ok(if model.backend == "cpu" {
                Heard::new("recovered text".into(), Some("de".into()))
            } else {
                String::new().into()
            })
        };
        let first = decode(&mut model).unwrap();
        let result =
            retry_empty_gpu_decode(&mut model, true, &samples, first, &mut decode, fake_cpu)
                .unwrap();
        assert_eq!(calls, ["gpu", "cpu"]);
        assert_eq!(model.backend, "cpu");
        assert_eq!(result.value.text, "recovered text");
        assert!(result.installed_cpu);
        assert!(result.attempted);
    }

    #[test]
    fn whitespace_only_gpu_decode_counts_as_empty() {
        let _speech = override_for_test(Some(true));
        let samples = speech();
        let mut model = FakeModel { backend: "gpu" };
        let mut decode = |model: &mut FakeModel| -> Result<Heard> {
            Ok(if model.backend == "cpu" {
                "recovered text".into()
            } else {
                "  \n\t ".into()
            })
        };
        let first = decode(&mut model).unwrap();
        let result =
            retry_empty_gpu_decode(&mut model, true, &samples, first, &mut decode, fake_cpu)
                .unwrap();
        assert_eq!(result.value.text, "recovered text");
        assert!(result.installed_cpu);
    }

    #[test]
    fn nonempty_gpu_decode_never_loads_cpu_or_decodes_again() {
        let _speech = override_for_test(Some(true));
        let mut model = FakeModel { backend: "gpu" };
        let mut decode = |_: &mut FakeModel| -> Result<Heard> {
            panic!("a non-empty result must not decode again")
        };
        let result = retry_empty_gpu_decode(
            &mut model,
            true,
            &speech(),
            Heard::from("already heard"),
            &mut decode,
            |_: &FakeModel| -> Result<FakeModel> {
                panic!("a non-empty result must not load a CPU model")
            },
        )
        .unwrap();
        assert_eq!(model.backend, "gpu");
        assert_eq!(result.value.text, "already heard");
        assert!(!result.installed_cpu);
        assert!(!result.attempted);
    }

    #[test]
    fn empty_gpu_decode_without_confirmed_speech_never_tries_cpu() {
        let cases = [
            (Some(false), speech(), "detector heard no speech"),
            (None, speech(), "detector unavailable"),
            (Some(true), vec![0.0; 16_000], "digital silence"),
        ];
        for (verdict, samples, label) in cases {
            let _guard = override_for_test(verdict);
            let mut model = FakeModel { backend: "gpu" };
            let mut decode =
                |_: &mut FakeModel| -> Result<Heard> { panic!("{label}: must not decode again") };
            let result = retry_empty_gpu_decode(
                &mut model,
                true,
                &samples,
                Heard::from(""),
                &mut decode,
                |_: &FakeModel| -> Result<FakeModel> {
                    panic!("{label}: must not load a CPU model")
                },
            )
            .unwrap();
            assert!(result.value.text.is_empty(), "{label}");
            assert!(!result.installed_cpu, "{label}");
            assert!(!result.attempted, "{label}");
            assert_eq!(model.backend, "gpu", "{label}");
        }
    }

    #[test]
    fn empty_cpu_decode_does_not_load_another_model_or_retry() {
        let _speech = override_for_test(Some(true));
        let mut model = FakeModel { backend: "cpu" };
        let mut decode =
            |_: &mut FakeModel| -> Result<Heard> { panic!("a CPU decode must not retry") };
        let result = retry_empty_gpu_decode(
            &mut model,
            false,
            &speech(),
            Heard::from(""),
            &mut decode,
            |_: &FakeModel| -> Result<FakeModel> {
                panic!("a CPU decode must not load a CPU model")
            },
        )
        .unwrap();
        assert!(result.value.text.is_empty());
        assert!(!result.installed_cpu);
        assert!(!result.attempted);
        assert_eq!(model.backend, "cpu");
    }

    #[test]
    fn cpu_load_error_keeps_the_gpu_model_and_propagates() {
        let _speech = override_for_test(Some(true));
        let mut model = FakeModel { backend: "gpu" };
        let mut decode =
            |_: &mut FakeModel| -> Result<Heard> { panic!("no decode after a failed CPU load") };
        let error = retry_empty_gpu_decode(
            &mut model,
            true,
            &speech(),
            Heard::from(""),
            &mut decode,
            |_: &FakeModel| -> Result<FakeModel> { Err(eyre!("cpu load failed")) },
        )
        .err()
        .expect("a CPU load error must propagate");
        assert!(error.to_string().contains("cpu load failed"));
        assert_eq!(model.backend, "gpu");
    }

    #[test]
    fn cpu_retry_error_keeps_the_gpu_model_and_propagates() {
        let _speech = override_for_test(Some(true));
        let mut model = FakeModel { backend: "gpu" };
        let mut calls = Vec::new();
        let mut decode = |model: &mut FakeModel| -> Result<Heard> {
            calls.push(model.backend);
            Err(eyre!("transcription was cancelled"))
        };
        let error = retry_empty_gpu_decode(
            &mut model,
            true,
            &speech(),
            Heard::from(""),
            &mut decode,
            fake_cpu,
        )
        .err()
        .expect("a CPU retry error must propagate");
        assert!(error.to_string().contains("cancelled"));
        assert_eq!(calls, ["cpu"]);
        assert_eq!(model.backend, "gpu");
    }

    #[test]
    fn empty_cpu_retry_keeps_gpu_and_does_not_install_or_recurse() {
        let _speech = override_for_test(Some(true));
        let mut model = FakeModel { backend: "gpu" };
        let mut calls = Vec::new();
        let mut decode = |model: &mut FakeModel| -> Result<Heard> {
            calls.push(model.backend);
            Ok("  ".into())
        };
        let loads = std::rc::Rc::new(std::cell::Cell::new(0));
        let loads_for = loads.clone();
        let result = retry_empty_gpu_decode(
            &mut model,
            true,
            &speech(),
            Heard::from(""),
            &mut decode,
            move |model| {
                loads_for.set(loads_for.get() + 1);
                fake_cpu(model)
            },
        )
        .unwrap();
        assert!(result.value.text.trim().is_empty());
        assert!(!result.installed_cpu);
        assert!(result.attempted);
        assert_eq!(calls, ["cpu"]);
        assert_eq!(loads.get(), 1, "at most one CPU load and one retry");
        assert_eq!(model.backend, "gpu");
    }

    #[test]
    fn timed_transcripts_use_the_same_empty_retry() {
        let _speech = override_for_test(Some(true));
        let samples = speech();
        let mut model = FakeModel { backend: "gpu" };
        let mut decode = |model: &mut FakeModel| -> Result<Transcript> {
            Ok(Transcript {
                text: if model.backend == "cpu" {
                    "timed text".into()
                } else {
                    String::new()
                },
                ..Default::default()
            })
        };
        let first = decode(&mut model).unwrap();
        let result =
            retry_empty_gpu_decode(&mut model, true, &samples, first, &mut decode, fake_cpu)
                .unwrap();
        assert_eq!(result.value.text, "timed text");
        assert!(result.installed_cpu);
        assert_eq!(model.backend, "cpu");
    }
}
