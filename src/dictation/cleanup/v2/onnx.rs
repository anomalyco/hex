//! Pure-Rust CPU ONNX runner for Labs › Clean up what I say v2 on Windows
//! and Linux, through `tract-onnx`.
//!
//! Reads `cleanup_tagger_v2.int8.onnx` (preferred, 32.5 MB) or
//! `cleanup_tagger_v2.onnx` (fp32 fallback) alongside `tokenizer.json` and
//! optional `runtime.json` from `<models>/cleanup-v2/` (or
//! `HEX_CLEANUP_V2_DIR`). If the model or tokenizer is missing, loading
//! returns `Skip::NotInstalled` so dictations paste as heard without error.
//!
//! Dynamically quantized exports (`cleanup_tagger_v2.int8.onnx`) store INT8
//! linear weights behind `DynamicQuantizeLinear -> MatMulInteger -> Cast ->
//! Mul`. Standard ONNX `DynamicQuantizeLinear` quantizes activations
//! per-tensor, which lets GeGLU outlier channels crush normal tokens to the
//! zero point. On load we fold those quantized weight projections back to
//! `f32` `MatMul`s (weight-only INT8 dequantization, matching Core ML's
//! weight-only quantization on macOS), eliminating activation-quantization
//! drift while keeping the 32.5 MB on-disk artifact. Single-threaded x64
//! takes 112-138 ms at T=200 (350-365 ms at T=512). A private four-thread
//! executor and 256-token windows bound CPU contention and long-line latency.

mod model;
use super::super::stage::Skip;
use super::bpe::Bpe;
use super::decode::{ACTIONS, CASES, PUNCTS, SPANS, WordLogits};
use super::runtime::{self, RUNTIME, Scored, TOKENIZER, WARM_UP, Warm};
#[cfg(test)]
pub(super) use model::run_heads_with_executor;
pub(super) use model::{Loaded, run_heads};
#[cfg(test)]
use model::{dequantize_dynamic_matmuls, tensor_to_f32};
use std::path::{Path, PathBuf};
#[cfg(test)]
use tract_onnx::pb::{GraphProto, ModelProto, NodeProto, TensorProto, tensor_proto::DataType};

pub(super) const MODEL_INT8: &str = "cleanup_tagger_v2.int8.onnx";
pub(super) const MODEL_FP32: &str = "cleanup_tagger_v2.onnx";

const HEAD_OUTPUTS: [&str; 4] = [
    "action_logits",
    "punct_logits",
    "case_logits",
    "span_logits",
];

/// Finds the ONNX model file in `folder`, preferring the INT8 export and
/// falling back to the FP32 export. A folder missing the tokenizer or both
/// model files is not installed.
pub(super) fn model_path(folder: &Path) -> Result<PathBuf, Skip> {
    if !folder.join(TOKENIZER).is_file() {
        return Err(Skip::NotInstalled);
    }
    let int8 = folder.join(MODEL_INT8);
    if int8.is_file() {
        return Ok(int8);
    }
    let fp32 = folder.join(MODEL_FP32);
    if fp32.is_file() {
        return Ok(fp32);
    }
    Err(Skip::NotInstalled)
}

impl Loaded {
    /// Loads and optimizes an ONNX cleanup v2 export from `path`.
    pub(super) fn from_path(path: &Path) -> Result<Self, String> {
        Self::with_heads(
            path,
            &HEAD_OUTPUTS,
            if path.to_string_lossy().ends_with(".int8.onnx") {
                Some(44)
            } else {
                None
            },
        )
    }
}

pub(super) fn run(model: &Loaded, input_ids: &[i32]) -> Result<Vec<WordLogits>, String> {
    let heads = run_heads(model, input_ids, &[ACTIONS, PUNCTS, CASES, SPANS])?;
    let count = input_ids.len();
    let action = &heads[0];
    let punct = &heads[1];
    let casing = &heads[2];
    let span = &heads[3];
    fn row<const N: usize>(values: &[f32], at: usize) -> [f32; N] {
        values[at * N..(at + 1) * N].try_into().unwrap_or([0.0; N])
    }

    Ok((0..count)
        .map(|at| WordLogits {
            action: row(action, at),
            punct: row(punct, at),
            case: row(casing, at),
            span: row(span, at),
        })
        .collect())
}

/// Loads the ONNX model, tokenizer, and optional `runtime.json` from `folder`.
pub(super) fn load_from(folder: &Path) -> Result<Warm<Loaded>, Skip> {
    let path = model_path(folder)?;
    let started = std::time::Instant::now();
    let read = |name: &str| std::fs::read_to_string(folder.join(name));
    let tokenizer = read(TOKENIZER)
        .map_err(|error| error.to_string())
        .and_then(|json| Bpe::from_json(&json))
        .map_err(Skip::Failed)?;
    let mut settings = runtime::settings(read(RUNTIME).ok().as_deref()).map_err(Skip::Failed)?;
    settings.max_tokens = settings.max_tokens.min(256);
    let model = Loaded::from_path(&path).map_err(|error| {
        tracing::warn!(%error, "could not load the cleanup v2 ONNX model");
        Skip::Failed(error)
    })?;
    let warm = Warm {
        model,
        tokenizer,
        settings,
    };
    let loaded_ms = started.elapsed().as_millis() as u64;
    let warm_up: Vec<String> = WARM_UP.split(' ').map(str::to_owned).collect();
    runtime::score(&warm, &warm_up, run).map_err(Skip::Failed)?;
    tracing::info!(
        elapsed_ms = loaded_ms,
        warm_up_ms = started.elapsed().as_millis() as u64 - loaded_ms,
        model = %path.file_name().unwrap_or_default().to_string_lossy(),
        keep_bias = warm.settings.decode.keep_bias,
        min_edit_prob = warm.settings.decode.min_edit_prob,
        "the cleanup v2 ONNX model is loaded"
    );
    Ok(warm)
}

/// The ONNX model in the v2 folder, loaded with its tokenizer and decode.
#[cfg(any(not(target_os = "macos"), test))]
#[derive(Clone, Copy)]
pub(super) struct OnnxV2;

#[cfg(any(not(target_os = "macos"), test))]
impl super::super::tagger::Runtime for OnnxV2 {
    type Model = Warm<Loaded>;
    type Input = Vec<String>;
    type Output = Scored;

    fn load(&self) -> Result<Self::Model, Skip> {
        let folder = runtime::folder().map_err(|error| Skip::Failed(error.to_string()))?;
        match load_from(&folder) {
            Err(Skip::NotInstalled) if runtime::uses_default_folder() => {
                #[cfg(not(test))]
                super::super::model::start_install_v2();
                Err(Skip::ModelMissing)
            }
            other => other,
        }
    }

    fn run(warm: &Self::Model, words: &Vec<String>) -> Result<Scored, String> {
        runtime::score(warm, words, run)
    }

    fn run_before(
        warm: &Self::Model,
        words: &Vec<String>,
        deadline: std::time::Instant,
    ) -> Result<Scored, String> {
        runtime::score_before(warm, words, Some(deadline), run)
    }

    /// Labs › Free memory when idle's time, while that lab is on.
    fn idle(&self) -> Option<std::time::Duration> {
        crate::labs::unload_idle()
    }
}

#[cfg(test)]
mod tests {
    use tract_onnx::pb::ValueInfoProto;

    use super::*;
    use crate::dictation::cleanup::tagger::Runtime;

    #[test]
    fn model_path_prefers_int8_falls_back_to_fp32_and_skips_when_missing() {
        let scratch = super::super::super::archive::tests::Scratch::new("cleanup-v2-onnx");
        let folder = scratch.0.join("cleanup-v2");
        assert_eq!(model_path(&folder), Err(Skip::NotInstalled));
        assert!(matches!(load_from(&folder), Err(Skip::NotInstalled)));

        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(MODEL_INT8), b"stub").unwrap();
        assert_eq!(model_path(&folder), Err(Skip::NotInstalled), "no tokenizer");

        std::fs::write(folder.join(TOKENIZER), "{}").unwrap();
        assert_eq!(model_path(&folder).unwrap(), folder.join(MODEL_INT8));

        // When both exist, int8 wins.
        std::fs::write(folder.join(MODEL_FP32), b"stub").unwrap();
        assert_eq!(model_path(&folder).unwrap(), folder.join(MODEL_INT8));

        // Without int8, fp32 is used.
        std::fs::remove_file(folder.join(MODEL_INT8)).unwrap();
        assert_eq!(model_path(&folder).unwrap(), folder.join(MODEL_FP32));

        // Without either ONNX file, it skips cleanly.
        std::fs::remove_file(folder.join(MODEL_FP32)).unwrap();
        assert_eq!(model_path(&folder), Err(Skip::NotInstalled));
        let _ = OnnxV2.idle();
    }

    #[test]
    fn dequantize_dynamic_matmuls_folds_quantized_projection_and_prunes_dead_nodes() {
        let mut proto = ModelProto {
            graph: Some(GraphProto {
                node: vec![
                    NodeProto {
                        input: vec!["x".into()],
                        output: vec!["x_q".into(), "x_s".into(), "x_zp".into()],
                        name: "dql".into(),
                        op_type: "DynamicQuantizeLinear".into(),
                        ..Default::default()
                    },
                    NodeProto {
                        input: vec!["x_s".into(), "w_s".into()],
                        output: vec!["s_mul".into()],
                        name: "scales".into(),
                        op_type: "Mul".into(),
                        ..Default::default()
                    },
                    NodeProto {
                        input: vec!["x_q".into(), "w_q".into(), "x_zp".into(), "w_zp".into()],
                        output: vec!["y_q".into()],
                        name: "mmi".into(),
                        op_type: "MatMulInteger".into(),
                        ..Default::default()
                    },
                    NodeProto {
                        input: vec!["y_q".into()],
                        output: vec!["y_f32".into()],
                        name: "cast".into(),
                        op_type: "Cast".into(),
                        ..Default::default()
                    },
                    NodeProto {
                        input: vec!["y_f32".into(), "s_mul".into()],
                        output: vec!["out".into()],
                        name: "out_mul".into(),
                        op_type: "Mul".into(),
                        ..Default::default()
                    },
                ],
                initializer: vec![
                    TensorProto {
                        dims: vec![2, 2],
                        data_type: DataType::Int8 as i32,
                        name: "w_q".into(),
                        raw_data: vec![2u8, (-4i8) as u8, 6u8, 8u8],
                        ..Default::default()
                    },
                    TensorProto {
                        dims: vec![2],
                        data_type: DataType::Int8 as i32,
                        name: "w_zp".into(),
                        raw_data: vec![0u8, 2u8],
                        ..Default::default()
                    },
                    TensorProto {
                        dims: vec![2],
                        data_type: DataType::Float as i32,
                        name: "w_s".into(),
                        float_data: vec![0.5, 0.25],
                        ..Default::default()
                    },
                ],
                output: vec![ValueInfoProto {
                    name: "out".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        };

        assert_eq!(dequantize_dynamic_matmuls(&mut proto), 1);
        let graph = proto.graph.as_ref().unwrap();
        assert_eq!(graph.node.len(), 1);
        assert_eq!(graph.node[0].op_type, "MatMul");
        assert_eq!(graph.node[0].input, ["x", "w_q__dequant_f32"]);
        assert_eq!(graph.node[0].output, ["out"]);
        assert_eq!(graph.initializer.len(), 1);
        let deq = tensor_to_f32(&graph.initializer[0]).unwrap();
        // [(2 - 0)*0.5, (-4 - 2)*0.25, (6 - 0)*0.5, (8 - 2)*0.25]
        assert_eq!(deq, [1.0, -1.5, 3.0, 1.5]);

        // Running a second time on the FP32 graph is a no-op.
        assert_eq!(dequantize_dynamic_matmuls(&mut proto), 0);
    }
}
