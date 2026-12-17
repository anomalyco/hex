//! Local PP-OCRv6 small OCR for focused-window dictation context.
//!
//! Pure-Rust CPU inference through the existing tract ONNX runtime. Weights
//! are pinned by size and SHA-256 and downloaded on first enable; nothing is
//! sent over the network while dictating, and OCR text is kept out of
//! diagnostic logs. When transcription runs, the prompt text is recorded on
//! that History entry (`ocr_prompt`).
//!
//! Explicit Labs › Read text from screen (`labs.local_ocr`, off by default)
//! gates local dictation OCR and hotkey Console OCR. Local dictation still
//! starts it only for prompt-reading local models; hotkey Console captures
//! include it for transcription prompts (OCR first, hotwords last within the
//! 500-char prompt budget) and for chat requests without an attached
//! screenshot (16 KiB cap). Programmatic `/dictations`, History Retry, and
//! Annotate never start or attach local OCR; OCR failures are fail-open.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use fs2::FileExt;
use image::RgbImage;
use tract_onnx::prelude::*;

mod geometry;
mod postprocess;
mod recognize;

use postprocess::{DetParams, DetectedBox, db_postprocess};
use recognize::{Charset, REC_HEIGHT, preprocess, rec_preprocess, rec_tensor, rectify_crop};

type Runnable = Arc<TypedRunnableModel>;

struct Artifact {
    file: &'static str,
    url: &'static str,
    bytes: u64,
    sha256: &'static str,
}

const DET: Artifact = Artifact {
    file: "det.onnx",
    url: "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_det_onnx/resolve/28fe5895c24fd108c19eb3e8479f4ab385fbfc62/inference.onnx",
    bytes: 9_880_512,
    sha256: "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e",
};

const REC: Artifact = Artifact {
    file: "rec.onnx",
    url: "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.onnx",
    bytes: 21_159_378,
    sha256: "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634",
};

const PIN: &str = "PP-OCRv6_small-20260618";

struct PlanCache {
    map: HashMap<(u32, u32), Runnable>,
    order: VecDeque<(u32, u32)>,
    cap: usize,
}

impl PlanCache {
    fn new(cap: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            cap: cap.max(1),
        }
    }

    fn touch(&mut self, key: (u32, u32)) {
        if let Some(pos) = self.order.iter().position(|k| *k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key);
    }

    fn insert(&mut self, key: (u32, u32), plan: Runnable) {
        self.map.insert(key, plan);
        self.touch(key);
        while self.order.len() > self.cap {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
    }
}

struct Compiled {
    infer: InferenceModel,
    cache: Mutex<PlanCache>,
    label: &'static str,
}

impl Compiled {
    fn from_bytes(label: &'static str, bytes: &[u8]) -> Result<Self, String> {
        let onnx = tract_onnx::onnx()
            .with_ignore_value_info(true)
            .with_ignore_output_shapes(true);
        let infer = onnx
            .model_for_read(&mut Cursor::new(bytes))
            .map_err(|error| format!("could not read the {label} ONNX model: {error}"))?;
        Ok(Self {
            infer,
            cache: Mutex::new(PlanCache::new(16)),
            label,
        })
    }

    fn plan_for(&self, h: u32, w: u32) -> Result<Runnable, String> {
        let mut cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(plan) = cache.map.get(&(h, w)).cloned() {
            cache.touch((h, w));
            return Ok(plan);
        }
        let plan = self
            .infer
            .clone()
            .with_input_fact(0, f32::fact([1, 3, h as usize, w as usize]).into())
            .map_err(|error| format!("could not set the {} input shape: {error}", self.label))?
            .into_optimized()
            .map_err(|error| format!("could not optimize the {} model: {error}", self.label))?
            .into_runnable()
            .map_err(|error| format!("could not plan the {} model: {error}", self.label))?;
        cache.insert((h, w), plan.clone());
        Ok(plan)
    }

    fn run(&self, h: u32, w: u32, tensor: Tensor) -> Result<(Vec<usize>, Vec<f32>), String> {
        let plan = self.plan_for(h, w)?;
        let inputs: TVec<TValue> = tvec!(tensor.into());
        let outputs =
            tract_linalg::multithread::multithread_tract_scope(executor(), || plan.run(inputs))
                .map_err(|error| format!("the {} ONNX model failed to run: {error}", self.label))?;
        let output = outputs
            .first()
            .ok_or_else(|| format!("the {} ONNX model returned no outputs", self.label))?;
        output_f32(output)
    }
}

fn executor() -> tract_linalg::multithread::Executor {
    static POOL: OnceLock<tract_linalg::multithread::Executor> = OnceLock::new();
    POOL.get_or_init(|| tract_linalg::multithread::Executor::multithread_with_name(4, "hex-ocr"))
        .clone()
}

fn output_f32(tensor: &TValue) -> Result<(Vec<usize>, Vec<f32>), String> {
    let shape: Vec<usize> = tensor.shape().to_vec();
    let view = tensor
        .try_as_plain_ram()
        .and_then(|plain| plain.as_slice::<f32>())
        .map_err(|error| format!("OCR output is not f32: {error}"))?;
    if view.iter().any(|value| !value.is_finite()) {
        return Err("OCR output contains non-finite values".into());
    }
    Ok((shape, view.to_vec()))
}

struct OcrEngine {
    det: Compiled,
    rec: Compiled,
    charset: Charset,
}

impl OcrEngine {
    fn load(det_path: &Path, rec_path: &Path) -> Result<Self, String> {
        let det_bytes =
            fs::read(det_path).map_err(|error| format!("could not read OCR detector: {error}"))?;
        let rec_bytes = fs::read(rec_path)
            .map_err(|error| format!("could not read OCR recognizer: {error}"))?;
        Ok(Self {
            det: Compiled::from_bytes("detector", &det_bytes)?,
            rec: Compiled::from_bytes("recognizer", &rec_bytes)?,
            charset: Charset::small(),
        })
    }

    fn detect(&self, img: &RgbImage) -> Result<Vec<DetectedBox>, String> {
        let pre = preprocess(img);
        let tensor = pre.tensor()?;
        let (shape, prob) = self.det.run(pre.resize_h, pre.resize_w, tensor)?;
        let net_w = pre.resize_w as usize;
        let net_h = pre.resize_h as usize;
        if prob.len() != net_w * net_h {
            return Err(format!(
                "unexpected detector output {shape:?} for {net_w}x{net_h} input"
            ));
        }
        let params = DetParams::default();
        Ok(db_postprocess(&prob, net_w, net_h, &pre, &params))
    }

    fn recognize_strip(&self, crop: &RgbImage) -> Result<(String, f32), String> {
        let (data, pad_w) = rec_preprocess(crop);
        let tensor = rec_tensor(&data, pad_w)?;
        let (shape, probs) = self.rec.run(REC_HEIGHT, pad_w, tensor)?;
        if shape.len() != 3 || shape[0] != 1 {
            return Err(format!("unexpected recognizer output shape {shape:?}"));
        }
        let (t, c) = (shape[1], shape[2]);
        if c != self.charset.num_classes() {
            return Err(format!(
                "OCR charset has {} classes but model outputs {c}",
                self.charset.num_classes()
            ));
        }
        Ok(self.charset.ctc_decode(&probs, t, c))
    }

    fn ocr(&self, img: &RgbImage) -> Result<Vec<String>, String> {
        let mut boxes = self.detect(img)?;
        boxes.sort_by(|a, b| {
            let ay = a.points.iter().map(|p| p.1).fold(f32::MAX, f32::min);
            let by = b.points.iter().map(|p| p.1).fold(f32::MAX, f32::min);
            let ax = a.points.iter().map(|p| p.0).fold(f32::MAX, f32::min);
            let bx = b.points.iter().map(|p| p.0).fold(f32::MAX, f32::min);
            if (ay - by).abs() <= 10.0 {
                ax.total_cmp(&bx)
            } else {
                ay.total_cmp(&by)
            }
        });
        let mut lines = Vec::new();
        for b in boxes {
            let crop = rectify_crop(img, &b.points);
            let (text, _score) = self.recognize_strip(&crop)?;
            let text = text.trim();
            if !text.is_empty() {
                lines.push(text.to_owned());
            }
        }
        Ok(lines)
    }
}

static ENGINE: OnceLock<Mutex<Option<Arc<OcrEngine>>>> = OnceLock::new();

fn model_folder() -> Option<PathBuf> {
    crate::transcription::models::models_dir()
        .ok()
        .map(|dir| dir.join("ocr-ppocrv6"))
}

fn is_installed(folder: &Path) -> bool {
    if fs::read_to_string(folder.join(".pin"))
        .ok()
        .as_deref()
        .map(str::trim)
        != Some(PIN)
    {
        return false;
    }
    [&DET, &REC].iter().all(|artifact| {
        fs::metadata(folder.join(artifact.file)).is_ok_and(|meta| meta.len() == artifact.bytes)
    })
}

fn engine() -> Result<Arc<OcrEngine>, String> {
    let Some(folder) = model_folder() else {
        return Err("the models directory is unavailable".into());
    };
    if !is_installed(&folder) {
        return Err("the local OCR model is not installed".into());
    }
    let slot = ENGINE.get_or_init(|| Mutex::new(None));
    let mut slot = slot.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(engine) = slot.as_ref() {
        return Ok(engine.clone());
    }
    let loaded = Arc::new(OcrEngine::load(
        &folder.join(DET.file),
        &folder.join(REC.file),
    )?);
    *slot = Some(loaded.clone());
    Ok(loaded)
}

/// Reads text from one quiet focused-window screenshot (JPEG bytes) with the
/// installed local PP-OCRv6 model. Returns lines joined by newlines.
pub(crate) fn recognize_jpeg(bytes: &[u8]) -> Result<String, String> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
        .map_err(|error| format!("could not decode the window screenshot: {error}"))?
        .to_rgb8();
    let engine = engine()?;
    let lines = engine.ocr(&img)?;
    Ok(lines.join("\n"))
}

static INSTALLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAST_FAILURE: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

/// Starts installing the pinned PP-OCRv6 weights in the background when they
/// are missing. Never blocks the capture; retries at most once a minute.
pub(crate) fn prepare() {
    let Some(folder) = model_folder() else {
        return;
    };
    if is_installed(&folder) {
        return;
    }
    let last_failure = LAST_FAILURE.get_or_init(|| Mutex::new(None));
    if last_failure
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .is_some_and(|at| at.elapsed() < Duration::from_secs(60))
    {
        return;
    }
    if INSTALLING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("hex-ocr-model".into())
        .spawn(|| {
            let result = install();
            INSTALLING.store(false, std::sync::atomic::Ordering::Release);
            match result {
                Ok(()) => {
                    *last_failure
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()) = None;
                    tracing::info!("the local OCR model is installed");
                }
                Err(error) => {
                    *last_failure
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()) = Some(Instant::now());
                    tracing::debug!(%error, "could not install the local OCR model");
                }
            }
        });
    if spawned.is_err() {
        INSTALLING.store(false, std::sync::atomic::Ordering::Release);
    }
}

fn install() -> Result<(), String> {
    let models_dir = crate::transcription::models::models_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&models_dir).map_err(|e| e.to_string())?;
    let lock =
        File::create(models_dir.join(".ocr-ppocrv6.install.lock")).map_err(|e| e.to_string())?;
    lock.lock_exclusive().map_err(|e| e.to_string())?;
    let target = models_dir.join("ocr-ppocrv6");
    if is_installed(&target) {
        return Ok(());
    }
    let staging = models_dir.join(".ocr-ppocrv6.unpacking");
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    for artifact in [&DET, &REC] {
        let partial = models_dir.join(format!("{}.partial", artifact.file));
        if fs::metadata(&partial).is_ok_and(|meta| meta.len() > artifact.bytes) {
            let _ = fs::remove_file(&partial);
        }
        fetch(artifact, &partial)?;
        let length = fs::metadata(&partial).map_err(|e| e.to_string())?.len();
        if length != artifact.bytes {
            let _ = fs::remove_file(&partial);
            return Err(format!(
                "downloaded {length} bytes for {}, expected {}",
                artifact.file, artifact.bytes
            ));
        }
        let sha =
            crate::transcription::models::sha256_hex(&partial, None).map_err(|e| e.to_string())?;
        if !sha.eq_ignore_ascii_case(artifact.sha256) {
            let _ = fs::remove_file(&partial);
            return Err(format!("checksum mismatch for {}", artifact.file));
        }
        fs::rename(&partial, staging.join(artifact.file)).map_err(|e| e.to_string())?;
    }
    fs::write(staging.join(".pin"), PIN).map_err(|e| e.to_string())?;
    if target.exists() {
        fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
    }
    fs::rename(&staging, &target).map_err(|e| e.to_string())?;
    let _ = crate::durable::sync_directory(&models_dir);
    Ok(())
}

fn fetch(artifact: &Artifact, partial: &Path) -> Result<(), String> {
    use crate::desktop::process_exit::quitting;
    use std::sync::atomic::{AtomicBool, Ordering};
    let canceled = AtomicBool::new(quitting());
    crate::net::download(
        &crate::net::Download {
            url: artifact.url,
            user_agent: &format!("hex/{}", crate::VERSION),
            size: Some(artifact.bytes),
            canceled: Some(&canceled),
        },
        partial,
        |_| {
            if quitting() {
                canceled.store(true, Ordering::Relaxed);
            }
        },
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charset_has_one_blank_space_and_the_dictionary_entries() {
        let charset = Charset::small();
        assert_eq!(charset.num_classes(), 18_710);
    }

    #[test]
    fn recognizing_without_an_installed_model_is_an_error() {
        let bytes = [0x00u8; 4];
        assert!(recognize_jpeg(&bytes).is_err());
    }

    #[test]
    fn recognizes_a_sample_screenshot_when_test_models_are_available() {
        let Ok(path) = std::env::var("HEX_OCR_TEST_IMAGE") else {
            return;
        };
        let Ok(bytes) = fs::read(path) else {
            return;
        };
        let text = recognize_jpeg(&bytes).expect("sample OCR");
        eprintln!("OCR sample text: {text}");
        assert!(!text.trim().is_empty());
    }
}
