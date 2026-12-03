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
//! drift while keeping the 32.5 MB on-disk artifact and ~4 ms CPU latency.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use tract_onnx::pb::tensor_proto::DataType;
use tract_onnx::pb::{GraphProto, ModelProto, NodeProto, TensorProto};
use tract_onnx::prelude::*;

use super::super::stage::Skip;
use super::bpe::Bpe;
use super::decode::{ACTIONS, CASES, PUNCTS, SPANS, WordLogits};
use super::runtime::{self, RUNTIME, Scored, TOKENIZER, WARM_UP, Warm};

pub(super) const MODEL_INT8: &str = "cleanup_tagger_v2.int8.onnx";
pub(super) const MODEL_FP32: &str = "cleanup_tagger_v2.onnx";

const HEAD_OUTPUTS: [&str; 4] = [
    "action_logits",
    "punct_logits",
    "case_logits",
    "span_logits",
];

type Runnable = std::sync::Arc<TypedRunnableModel>;

/// One loaded ONNX cleanup v2 model ready to score variable-length windows.
pub(super) struct Loaded {
    plan: Runnable,
    input_ids_slot: usize,
    attention_mask_slot: Option<usize>,
    input_count: usize,
    head_outputs: [usize; 4],
}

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
        let onnx = tract_onnx::onnx()
            .with_ignore_value_info(true)
            .with_ignore_output_shapes(true);
        let mut proto = onnx
            .proto_model_for_path(path)
            .map_err(|error| format!("could not read the cleanup v2 ONNX model: {error}"))?;
        let graph = proto
            .graph
            .as_ref()
            .ok_or_else(|| "the cleanup v2 ONNX model has no graph".to_owned())?;
        let (input_ids_slot, attention_mask_slot, input_count) = input_slots(graph)?;
        let head_outputs = head_output_slots(graph)?;
        let _ = dequantize_dynamic_matmuls(&mut proto);

        let mut model = onnx
            .model_for_proto_model(&proto)
            .map_err(|error| format!("could not parse the cleanup v2 ONNX model: {error}"))?;
        let seq_len = model.symbols.sym("seq_len");
        let fact = InferenceFact::dt_shape(i64::datum_type(), tvec!(1.to_dim(), seq_len.to_dim()));
        for slot in 0..input_count {
            model
                .set_input_fact(slot, fact.clone())
                .map_err(|error| format!("could not bind cleanup v2 input {slot}: {error}"))?;
        }
        let plan = model
            .into_optimized()
            .and_then(TypedModel::into_runnable)
            .map_err(|error| format!("could not optimize the cleanup v2 ONNX model: {error}"))?;
        Ok(Self {
            plan,
            input_ids_slot,
            attention_mask_slot,
            input_count,
            head_outputs,
        })
    }
}

/// Locates `input_ids` and optional `attention_mask` among the graph's real
/// (non-initializer) inputs.
fn input_slots(graph: &GraphProto) -> Result<(usize, Option<usize>, usize), String> {
    let initializers: HashSet<&str> = graph.initializer.iter().map(|t| t.name.as_str()).collect();
    let inputs: Vec<&str> = graph
        .input
        .iter()
        .map(|v| v.name.as_str())
        .filter(|name| !initializers.contains(name))
        .collect();
    if inputs.is_empty() {
        return Err("the cleanup v2 ONNX model declares no inputs".into());
    }
    let input_ids_slot = inputs
        .iter()
        .position(|&name| name == "input_ids")
        .ok_or_else(|| "the cleanup v2 ONNX model has no input_ids input".to_owned())?;
    let attention_mask_slot = inputs.iter().position(|&name| name == "attention_mask");
    let expected = 1 + usize::from(attention_mask_slot.is_some());
    if inputs.len() != expected {
        return Err(format!(
            "the cleanup v2 ONNX model expects unexpected inputs: {inputs:?}"
        ));
    }
    Ok((input_ids_slot, attention_mask_slot, inputs.len()))
}

/// Locates the four head outputs by name in `graph`.
fn head_output_slots(graph: &GraphProto) -> Result<[usize; 4], String> {
    let mut slots = [0usize; 4];
    for (head, wanted) in HEAD_OUTPUTS.iter().enumerate() {
        slots[head] = graph
            .output
            .iter()
            .position(|o| o.name == *wanted)
            .ok_or_else(|| format!("the cleanup v2 ONNX model is missing output {wanted}"))?;
    }
    Ok(slots)
}

/// One run over `input_ids`: each token's four heads.
pub(super) fn run(model: &Loaded, input_ids: &[i32]) -> Result<Vec<WordLogits>, String> {
    let count = input_ids.len();
    if count == 0 {
        return Err("the cleanup v2 model was given no words".into());
    }
    let ids: Vec<i64> = input_ids.iter().map(|&id| i64::from(id)).collect();
    let ids_tensor = tract_ndarray::Array2::from_shape_vec((1, count), ids)
        .map_err(|error| error.to_string())?
        .into_tensor();

    let mut inputs: TVec<TValue> = tvec![TValue::from(ids_tensor.clone()); model.input_count];
    inputs[model.input_ids_slot] = ids_tensor.into();
    if let Some(mask_slot) = model.attention_mask_slot {
        let mask_tensor = tract_ndarray::Array2::from_shape_vec((1, count), vec![1_i64; count])
            .map_err(|error| error.to_string())?
            .into_tensor();
        inputs[mask_slot] = mask_tensor.into();
    }

    let outputs = model
        .plan
        .run(inputs)
        .map_err(|error| format!("the cleanup v2 ONNX model failed to run: {error}"))?;

    let slice = |slot: usize, classes: usize| -> Result<&[f32], String> {
        let tensor = outputs
            .get(slot)
            .ok_or_else(|| "the cleanup v2 ONNX model returned too few outputs".to_owned())?;
        let view = tensor
            .try_as_plain_ram()
            .and_then(|plain| plain.as_slice::<f32>())
            .map_err(|error| format!("the cleanup v2 ONNX output is not f32: {error}"))?;
        let expected = count * classes;
        if view.len() != expected {
            return Err(format!(
                "the cleanup v2 ONNX output has {} values, expected {expected}",
                view.len()
            ));
        }
        Ok(view)
    };

    let action = slice(model.head_outputs[0], ACTIONS)?;
    let punct = slice(model.head_outputs[1], PUNCTS)?;
    let casing = slice(model.head_outputs[2], CASES)?;
    let span = slice(model.head_outputs[3], SPANS)?;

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

/// Folds `DynamicQuantizeLinear -> MatMulInteger -> Cast(f32) -> Mul(scales)`
/// subgraphs with constant INT8/UINT8 weights into plain `f32` `MatMul` nodes.
///
/// Returns how many projections were folded (0 on an already-FP32 model).
fn dequantize_dynamic_matmuls(proto: &mut ModelProto) -> usize {
    let Some(graph) = proto.graph.as_mut() else {
        return 0;
    };
    let inits: HashMap<String, usize> = graph
        .initializer
        .iter()
        .enumerate()
        .map(|(index, tensor)| (tensor.name.clone(), index))
        .collect();
    let producers: HashMap<String, usize> = graph
        .node
        .iter()
        .enumerate()
        .flat_map(|(index, node)| node.output.iter().map(move |out| (out.clone(), index)))
        .collect();

    let mut replacements: HashMap<usize, NodeProto> = HashMap::new();
    let mut new_inits: Vec<TensorProto> = Vec::new();
    let mut dequantized_weights: HashMap<(String, Option<String>, String), String> = HashMap::new();

    for (index, mul_out) in graph.node.iter().enumerate() {
        if mul_out.op_type != "Mul" || mul_out.input.len() != 2 || mul_out.output.len() != 1 {
            continue;
        }
        let Some((x_f32, w_q_name, w_zp_name, w_scale_name)) = match_quant_matmul(
            graph,
            &inits,
            &producers,
            &mul_out.input[0],
            &mul_out.input[1],
        )
        .or_else(|| {
            match_quant_matmul(
                graph,
                &inits,
                &producers,
                &mul_out.input[1],
                &mul_out.input[0],
            )
        }) else {
            continue;
        };

        let key = (w_q_name.clone(), w_zp_name.clone(), w_scale_name.clone());
        let w_name = if let Some(existing) = dequantized_weights.get(&key) {
            existing.clone()
        } else {
            let Some(tensor) = dequantize_weight(
                &graph.initializer[inits[&w_q_name]],
                w_zp_name
                    .as_deref()
                    .map(|name| &graph.initializer[inits[name]]),
                &graph.initializer[inits[&w_scale_name]],
            ) else {
                continue;
            };
            let name = tensor.name.clone();
            new_inits.push(tensor);
            dequantized_weights.insert(key, name.clone());
            name
        };

        replacements.insert(
            index,
            NodeProto {
                input: vec![x_f32, w_name],
                output: mul_out.output.clone(),
                name: format!("{}__f32", mul_out.name),
                op_type: "MatMul".into(),
                ..Default::default()
            },
        );
    }

    let replaced = replacements.len();
    if replaced == 0 {
        return 0;
    }
    for (index, node) in replacements {
        graph.node[index] = node;
    }
    graph.initializer.extend(new_inits);
    prune_dead_nodes(graph);
    replaced
}

fn match_quant_matmul(
    graph: &GraphProto,
    inits: &HashMap<String, usize>,
    producers: &HashMap<String, usize>,
    cast_out: &str,
    scales_out: &str,
) -> Option<(String, String, Option<String>, String)> {
    let cast = &graph.node[*producers.get(cast_out)?];
    if cast.op_type != "Cast" || cast.input.len() != 1 {
        return None;
    }
    let mmi = &graph.node[*producers.get(&cast.input[0])?];
    if mmi.op_type != "MatMulInteger" || mmi.input.len() < 3 {
        return None;
    }
    let dql = &graph.node[*producers.get(&mmi.input[0])?];
    if dql.op_type != "DynamicQuantizeLinear" || dql.input.len() != 1 || dql.output.len() != 3 {
        return None;
    }
    if mmi.input[0] != dql.output[0] || mmi.input[2] != dql.output[2] {
        return None;
    }
    let scales_mul = &graph.node[*producers.get(scales_out)?];
    if scales_mul.op_type != "Mul" || scales_mul.input.len() != 2 {
        return None;
    }
    let w_scale_name = if scales_mul.input[0] == dql.output[1] {
        scales_mul.input[1].clone()
    } else if scales_mul.input[1] == dql.output[1] {
        scales_mul.input[0].clone()
    } else {
        return None;
    };
    let w_q_name = mmi.input[1].clone();
    let w_zp_name = mmi.input.get(3).filter(|name| !name.is_empty()).cloned();
    if !inits.contains_key(&w_q_name) || !inits.contains_key(&w_scale_name) {
        return None;
    }
    if let Some(ref zp) = w_zp_name
        && !inits.contains_key(zp)
    {
        return None;
    }
    Some((dql.input[0].clone(), w_q_name, w_zp_name, w_scale_name))
}

fn dequantize_weight(
    w_q_tensor: &TensorProto,
    w_zp_tensor: Option<&TensorProto>,
    w_scale_tensor: &TensorProto,
) -> Option<TensorProto> {
    if w_q_tensor.dims.len() != 2 {
        return None;
    }
    let rows = usize::try_from(w_q_tensor.dims[0]).ok()?;
    let cols = usize::try_from(w_q_tensor.dims[1]).ok()?;
    let w_q = tensor_to_f32(w_q_tensor)?;
    let w_scale = tensor_to_f32(w_scale_tensor)?;
    let w_zp = match w_zp_tensor {
        Some(tensor) => tensor_to_f32(tensor)?,
        None => vec![0.0],
    };
    if w_q.len() != rows.checked_mul(cols)? {
        return None;
    }
    if !(w_scale.len() == 1 || w_scale.len() == cols) {
        return None;
    }
    if !(w_zp.len() == 1 || w_zp.len() == cols) {
        return None;
    }
    let mut raw_data = Vec::with_capacity(w_q.len() * 4);
    for (index, &q) in w_q.iter().enumerate() {
        let col = index % cols;
        let zp = if w_zp.len() == 1 { w_zp[0] } else { w_zp[col] };
        let scale = if w_scale.len() == 1 {
            w_scale[0]
        } else {
            w_scale[col]
        };
        raw_data.extend_from_slice(&((q - zp) * scale).to_le_bytes());
    }
    Some(TensorProto {
        dims: w_q_tensor.dims.clone(),
        data_type: DataType::Float as i32,
        name: format!("{}__dequant_f32", w_q_tensor.name),
        raw_data,
        ..Default::default()
    })
}

fn tensor_to_f32(tensor: &TensorProto) -> Option<Vec<f32>> {
    let dt = DataType::try_from(tensor.data_type).ok()?;
    match dt {
        DataType::Float => {
            if !tensor.float_data.is_empty() {
                Some(tensor.float_data.clone())
            } else if !tensor.raw_data.is_empty() {
                let (chunks, remainder) = tensor.raw_data.as_chunks::<4>();
                remainder
                    .is_empty()
                    .then(|| chunks.iter().copied().map(f32::from_le_bytes).collect())
            } else {
                None
            }
        }
        DataType::Int8 => {
            if !tensor.raw_data.is_empty() {
                Some(
                    tensor
                        .raw_data
                        .iter()
                        .map(|&b| f32::from(b as i8))
                        .collect(),
                )
            } else if !tensor.int32_data.is_empty() {
                Some(
                    tensor
                        .int32_data
                        .iter()
                        .map(|&v| f32::from(v as i8))
                        .collect(),
                )
            } else {
                None
            }
        }
        DataType::Uint8 => {
            if !tensor.raw_data.is_empty() {
                Some(tensor.raw_data.iter().map(|&b| f32::from(b)).collect())
            } else if !tensor.int32_data.is_empty() {
                Some(
                    tensor
                        .int32_data
                        .iter()
                        .map(|&v| f32::from(v as u8))
                        .collect(),
                )
            } else {
                None
            }
        }
        _ => None,
    }
}

fn prune_dead_nodes(graph: &mut GraphProto) {
    let mut live: HashSet<String> = graph.output.iter().map(|o| o.name.clone()).collect();
    let mut keep = vec![false; graph.node.len()];
    for index in (0..graph.node.len()).rev() {
        if graph.node[index].output.iter().any(|o| live.contains(o)) {
            keep[index] = true;
            for input in &graph.node[index].input {
                live.insert(input.clone());
            }
        }
    }
    let mut cursor = 0;
    graph.node.retain(|_| {
        let kept = keep[cursor];
        cursor += 1;
        kept
    });
    graph
        .initializer
        .retain(|tensor| live.contains(&tensor.name));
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
    let settings = runtime::settings(read(RUNTIME).ok().as_deref()).map_err(Skip::Failed)?;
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
    if let Err(error) = runtime::score(&warm, &warm_up, run) {
        tracing::warn!(%error, "the cleanup v2 ONNX model's warm-up run failed");
    }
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
