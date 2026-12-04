//! Schema-3 folder loader shared by live cleanup and the offline evaluator.
//! The live tagger owns one loaded model on its existing worker thread.
use super::super::super::stage::Skip;
use super::super::bpe::Bpe;
use super::{
    Logits,
    config::{Asr, Config},
};
use std::{path::Path, sync::Arc, time::Instant};

pub(in crate::dictation::cleanup::v2) struct Runtime {
    tokenizer: Bpe,
    pub config: Arc<Config>,
    #[cfg(target_os = "macos")]
    model: super::super::super::tagger::Loaded,
    #[cfg(not(target_os = "macos"))]
    model: super::super::onnx::Loaded,
}

impl Runtime {
    pub fn load(folder: &Path) -> Result<Self, Skip> {
        let read = |name: &str| {
            std::fs::read_to_string(folder.join(name)).map_err(|e| Skip::Failed(e.to_string()))
        };
        let config = Config::parse(&read("runtime.json")?).map_err(Skip::Failed)?;
        let tokenizer = Bpe::from_json(&read("tokenizer.json")?).map_err(Skip::Failed)?;
        if config.prefix_tokens {
            for token in [
                "<asr:qwen3>",
                "<asr:parakeet>",
                "<asr:apple>",
                "<style:prose>",
                "<style:casual>",
            ] {
                tokenizer.prefix_id(token).map_err(Skip::Failed)?;
            }
        }
        #[cfg(target_os = "macos")]
        let model = {
            use super::super::super::tagger::{compile, load};
            let compiled =
                super::super::runtime::compiled_for(folder, "CleanupTaggerV3.mlpackage", compile)?;
            load(&compiled).map_err(|error| {
                let _ = std::fs::remove_dir_all(&compiled);
                Skip::Failed(error)
            })?
        };
        #[cfg(not(target_os = "macos"))]
        let model = super::super::onnx::Loaded::with_heads(
            &folder.join("cleanup_tagger_v3.int8.onnx"),
            &super::config::OUTPUTS,
            Some(config.expected_folded_matmuls),
        )
        .map_err(Skip::Failed)?;
        let loaded = Self {
            tokenizer,
            config: Arc::new(config),
            model,
        };
        let words: Vec<_> = super::super::runtime::WARM_UP
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        loaded
            .score(&words, Asr::Qwen3, false, None)
            .map_err(Skip::Failed)?;
        Ok(loaded)
    }

    pub fn score(
        &self,
        words: &[String],
        asr: Asr,
        casual: bool,
        deadline: Option<Instant>,
    ) -> Result<Vec<Logits>, String> {
        let prefix = if self.config.prefix_tokens {
            vec![
                self.tokenizer.prefix_id(&format!("<asr:{}>", asr.name()))?,
                self.tokenizer.prefix_id(if casual {
                    "<style:casual>"
                } else {
                    "<style:prose>"
                })?,
            ]
        } else {
            Vec::new()
        };
        let max = self
            .config
            .max_seq_len
            .min(if cfg!(target_os = "macos") { 512 } else { 256 });
        let mut logits = vec![Logits::default(); words.len()];
        let mut margins = vec![0; words.len()];
        for window in self.tokenizer.overlapping(words, max, &prefix, 16) {
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Err("cleanup deadline expired".into());
            }
            #[cfg(target_os = "macos")]
            let heads = core_ml(&self.model, &window.input_ids)?;
            #[cfg(not(target_os = "macos"))]
            let heads = super::super::onnx::run_heads(
                &self.model,
                &window.input_ids,
                &super::config::WIDTHS,
            )?;
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Err("cleanup deadline expired".into());
            }
            let token_logits = Logits::from_heads(&heads, window.input_ids.len())?;
            for (local, &at) in window.first.iter().enumerate() {
                let i = window.words.start + local;
                let margin = local.min(window.first.len() - 1 - local) + 1;
                if margin > margins[i] {
                    logits[i] = token_logits[at].clone();
                    margins[i] = margin;
                }
            }
        }
        if margins.contains(&0) {
            return Err("cleanup v3 missing atom scores".into());
        }
        Ok(logits)
    }
}

#[cfg(target_os = "macos")]
fn core_ml(
    model: &super::super::super::tagger::Loaded,
    ids: &[i32],
) -> Result<Vec<Vec<f32>>, String> {
    use std::ffi::{c_char, c_void};
    unsafe extern "C" {
        fn hex_cleanup_tagger_v3_run(
            model: *mut c_void,
            ids: *const i32,
            length: i32,
            action: *mut f32,
            left: *mut f32,
            right: *mut f32,
            case: *mut f32,
            span: *mut f32,
            error: *mut *mut c_char,
        ) -> bool;
    }
    let n = i32::try_from(ids.len()).map_err(|e| e.to_string())?;
    let mut heads: Vec<Vec<f32>> = super::config::WIDTHS
        .iter()
        .map(|w| vec![0.; ids.len() * w])
        .collect();
    let mut error = std::ptr::null_mut();
    // SAFETY: each destination owns T*width writable floats for the duration
    // of the call; ids has T integers and model stays retained while borrowed.
    let ok = unsafe {
        hex_cleanup_tagger_v3_run(
            model.as_ptr(),
            ids.as_ptr(),
            n,
            heads[0].as_mut_ptr(),
            heads[1].as_mut_ptr(),
            heads[2].as_mut_ptr(),
            heads[3].as_mut_ptr(),
            heads[4].as_mut_ptr(),
            &mut error,
        )
    };
    if !ok {
        return Err(super::super::super::tagger::take_error(error));
    }
    Ok(heads)
}
