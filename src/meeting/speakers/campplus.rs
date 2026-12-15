//! Pure-Rust `tract-onnx` speaker embedding runner for 3D-Speaker CAM++.
//!
//! Compiles a single concrete `[1, 200, 80]` (2.0 s) `tract-onnx` plan so
//! constant-folding eliminates dynamic shape workspaces (~35 MB total RSS and
//! ~12 ms per window on CPU). Clips shorter than 2.0 s mirror-reflect their
//! CMN-normalized frames without boundary jumps; longer turns average up to
//! three evenly spaced 2.0 s crops. Embeddings zeroize on drop.

use std::path::Path;
use std::sync::Arc;

use tract_onnx::prelude::*;
use zeroize::Zeroize;

use super::fbank::{FbankExtractor, MEL_BINS};

const MIN_FRAMES: usize = 40;
pub(super) const WINDOW_FRAMES: usize = 200;
const CROP_HOP_FRAMES: usize = 150;
const MAX_CROPS: usize = 3;

type Runnable = Arc<TypedRunnableModel>;

#[cfg(test)]
thread_local! {
    // Count the expensive calls, independent of the model and the speed of the test host.
    pub(super) static INFERRED_WINDOWS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// An L2-normalized speaker embedding held strictly in RAM and zeroized when
/// dropped. Never serialized, logged, or persisted.
#[derive(Clone)]
pub(super) struct Embedding(Vec<f32>);

impl Drop for Embedding {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl Embedding {
    pub(super) fn from_raw(mut values: Vec<f32>) -> Option<Self> {
        let norm_sq: f32 = values.iter().map(|v| v * v).sum();
        if !norm_sq.is_finite() || norm_sq <= 1e-12 {
            values.zeroize();
            return None;
        }
        let inv = 1.0 / norm_sq.sqrt();
        for v in &mut values {
            *v *= inv;
        }
        Some(Self(values))
    }

    pub(super) fn dim(&self) -> usize {
        self.0.len()
    }

    pub(super) fn as_slice(&self) -> &[f32] {
        &self.0
    }

    pub(super) fn cosine(&self, other: &Self) -> f32 {
        debug_assert_eq!(self.0.len(), other.0.len());
        self.0
            .iter()
            .zip(&other.0)
            .map(|(a, b)| a * b)
            .sum::<f32>()
            .clamp(-1.0, 1.0)
    }
}

pub(super) struct CampPlus {
    plan: Runnable,
    fbank: FbankExtractor,
    dim: usize,
}

impl CampPlus {
    pub(super) fn from_path(path: &Path) -> Result<Self, String> {
        let plan = tract_onnx::onnx()
            .with_ignore_output_shapes(true)
            .model_for_path(path)
            .map_err(|e| format!("could not load speaker ONNX model: {e}"))?
            .with_input_fact(
                0,
                InferenceFact::dt_shape(f32::datum_type(), tvec![1, WINDOW_FRAMES, MEL_BINS]),
            )
            .map_err(|e| format!("could not set speaker ONNX input shape: {e}"))?
            .into_optimized()
            .map_err(|e| format!("could not optimize speaker ONNX model: {e}"))?
            .into_runnable()
            .map_err(|e| format!("could not build speaker ONNX plan: {e}"))?;

        let probe_in =
            tract_ndarray::Array3::<f32>::zeros((1, WINDOW_FRAMES, MEL_BINS)).into_tensor();
        let probe_out = plan
            .run(tvec![probe_in.into()])
            .map_err(|e| format!("speaker ONNX warmup failed: {e}"))?;
        let view = probe_out[0]
            .to_plain_array_view::<f32>()
            .map_err(|e| format!("speaker ONNX output was not f32: {e}"))?;
        let dim = view.len();
        if dim == 0 {
            return Err("speaker ONNX output dimension was zero".into());
        }

        Ok(Self {
            plan,
            fbank: FbankExtractor::new(),
            dim,
        })
    }

    pub(super) fn embed(&self, samples: &[f32]) -> Option<Embedding> {
        let (num_frames, mut features) = self.fbank.extract(samples)?;
        if num_frames < MIN_FRAMES {
            features.zeroize();
            return None;
        }
        if num_frames <= WINDOW_FRAMES {
            let out = self.mirror_and_run(&features, num_frames);
            features.zeroize();
            return out;
        }

        let max_start = num_frames - WINDOW_FRAMES;
        let crops = (1 + max_start / CROP_HOP_FRAMES).min(MAX_CROPS);
        let mut sum = vec![0.0_f32; self.dim];
        let mut count = 0usize;
        for c in 0..crops {
            let start_frame = if crops == 1 {
                max_start / 2
            } else {
                max_start * c / (crops - 1)
            };
            let slice =
                features[start_frame * MEL_BINS..(start_frame + WINDOW_FRAMES) * MEL_BINS].to_vec();
            if let Some(emb) = self.run_window(slice) {
                for (acc, &v) in sum.iter_mut().zip(emb.as_slice()) {
                    *acc += v;
                }
                count += 1;
            }
        }
        features.zeroize();
        if count == 0 {
            sum.zeroize();
            return None;
        }
        Embedding::from_raw(sum)
    }

    /// Voiced-only CMN + symmetric mirror-padded scoring for short turns
    /// (`< 0.60 s`) that have at least 20 voiced frames (~215 ms of speech).
    pub(super) fn embed_short_padded(&self, samples: &[f32]) -> Option<Embedding> {
        let (voiced_frames, mut features) = self.fbank.extract_voiced(samples)?;
        let out = if voiced_frames <= WINDOW_FRAMES {
            self.mirror_and_run(&features, voiced_frames)
        } else {
            let mid = (voiced_frames - WINDOW_FRAMES) / 2;
            let slice = features[mid * MEL_BINS..(mid + WINDOW_FRAMES) * MEL_BINS].to_vec();
            self.run_window(slice)
        };
        features.zeroize();
        out
    }

    fn mirror_and_run(&self, features: &[f32], num_frames: usize) -> Option<Embedding> {
        let mut window = vec![0.0_f32; WINDOW_FRAMES * MEL_BINS];
        let period = (2 * num_frames - 2).max(1);
        for t in 0..WINDOW_FRAMES {
            let rem = t % period;
            let src = if rem < num_frames { rem } else { period - rem };
            window[t * MEL_BINS..(t + 1) * MEL_BINS]
                .copy_from_slice(&features[src * MEL_BINS..(src + 1) * MEL_BINS]);
        }
        self.run_window(window)
    }

    fn run_window(&self, window: Vec<f32>) -> Option<Embedding> {
        let tensor = tract_ndarray::Array3::from_shape_vec((1, WINDOW_FRAMES, MEL_BINS), window)
            .ok()?
            .into_tensor();
        #[cfg(test)]
        INFERRED_WINDOWS.set(INFERRED_WINDOWS.get() + 1);
        let outputs = self.plan.run(tvec![tensor.into()]).ok()?;
        let view = outputs[0].to_plain_array_view::<f32>().ok()?;
        Embedding::from_raw(view.iter().copied().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedding_normalizes_and_computes_unit_cosine() {
        let a = Embedding::from_raw(vec![3.0, 4.0, 0.0]).unwrap();
        let b = Embedding::from_raw(vec![6.0, 8.0, 0.0]).unwrap();
        let c = Embedding::from_raw(vec![-4.0, 3.0, 0.0]).unwrap();
        assert!((a.cosine(&b) - 1.0).abs() < 1e-5);
        assert!(a.cosine(&c).abs() < 1e-5);
        assert!(Embedding::from_raw(vec![0.0, 0.0]).is_none());
    }
}
