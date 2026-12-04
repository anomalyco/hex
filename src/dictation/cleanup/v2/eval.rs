//! Offline NDJSON evaluator. The exact decoder runs without GUI, permissions,
//! downloads, logging dictated text, or the application's instance lock.
use super::super::guard::ProtectedTerms;
#[cfg(target_os = "macos")]
use super::bpe::Bpe;
use super::{atoms::Atoms, pipeline, post, runtime, v3};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, Write},
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(clap::Args)]
pub(crate) struct Args {
    #[arg(long)]
    model_dir: PathBuf,
    #[arg(long = "guard-mode", value_parser = ["pure"], default_value = "pure")]
    _guard_mode: String,
    #[arg(long, value_enum, default_value = "qwen3")]
    asr: v3::config::Asr,
    #[arg(long)]
    casual: bool,
}

#[derive(Deserialize)]
struct Case {
    id: serde_json::Value,
    text: String,
    #[serde(default)]
    protected_terms: Vec<String>,
    asr: Option<v3::config::Asr>,
    casual: Option<bool>,
}
#[derive(Serialize)]
struct Answer {
    id: serde_json::Value,
    rendered: String,
    actions: Vec<Vec<String>>,
    trace: Vec<String>,
    latency_ms: f64,
}

enum Model {
    #[cfg(target_os = "macos")]
    V2(Box<runtime::Warm<super::super::tagger::Loaded>>),
    #[cfg(not(target_os = "macos"))]
    V2(Box<runtime::Warm<super::onnx::Loaded>>),
    V3(Box<v3::runtime::Runtime>),
}
impl Model {
    fn load(folder: &std::path::Path) -> Result<Self, String> {
        let version = super::live::schema_at(folder)?;
        if version == 3 {
            return v3::runtime::Runtime::load(folder)
                .map(Box::new)
                .map(Self::V3)
                .map_err(|skip| skip.reason());
        }
        if version != 2 {
            return Err(format!("unsupported cleanup schema {version}"));
        }
        #[cfg(target_os = "macos")]
        {
            use super::super::tagger::{compile, load};
            let path = runtime::compiled(folder, compile).map_err(|e| format!("{e:?}"))?;
            let json = match std::fs::read_to_string(folder.join(runtime::RUNTIME)) {
                Ok(json) => Some(json),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e.to_string()),
            };
            let warm = runtime::Warm {
                model: load(&path)?,
                tokenizer: Bpe::from_json(
                    &std::fs::read_to_string(folder.join("tokenizer.json"))
                        .map_err(|e| e.to_string())?,
                )?,
                settings: runtime::settings(json.as_deref())?,
            };
            let words = runtime::WARM_UP
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            runtime::score_before(&warm, &words, None, runtime::run)?;
            Ok(Self::V2(Box::new(warm)))
        }
        #[cfg(not(target_os = "macos"))]
        super::onnx::load_from(folder)
            .map(Box::new)
            .map(Self::V2)
            .map_err(|e| format!("{e:?}"))
    }

    fn line(
        &self,
        text: &str,
        asr: v3::config::Asr,
        casual: bool,
        protection: (&ProtectedTerms, &post::CompoundVocabulary),
        deadline: Instant,
    ) -> Result<(String, Vec<String>), String> {
        let (terms, compounds) = protection;
        match self {
            Self::V3(model) => {
                let atoms = Atoms::new(text);
                let logits = model.score(&atoms.model_words(), asr, casual, Some(deadline))?;
                let (text, states, _) = v3::decode(&atoms, &logits, &model.config, asr, terms)?;
                Ok((
                    compounds.join(&text),
                    states
                        .iter()
                        .map(|&s| super::crf::ACTION_NAMES[s].into())
                        .collect(),
                ))
            }
            Self::V2(model) => {
                let heard: Vec<_> = text.split_whitespace().collect();
                let input: Vec<String> = heard.iter().map(|s| (*s).to_owned()).collect();
                #[cfg(target_os = "macos")]
                let scored = runtime::score_before(model, &input, Some(deadline), runtime::run)?;
                #[cfg(not(target_os = "macos"))]
                let scored =
                    runtime::score_before(model, &input, Some(deadline), super::onnx::run)?;
                let (rendered, actions, _) = pipeline::line(text, &scored, terms, compounds)?;
                Ok((rendered, actions.iter().map(|a| format!("{a:?}")).collect()))
            }
        }
    }
}

pub(crate) fn run(args: &Args) -> color_eyre::eyre::Result<()> {
    use color_eyre::eyre::eyre;
    let model = Model::load(&args.model_dir).map_err(|e| eyre!(e))?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let case: Case = serde_json::from_str(&line?)?;
        let started = Instant::now();
        let deadline = started + Duration::from_secs(1);
        let terms = ProtectedTerms::new(case.protected_terms.iter().map(String::as_str));
        let compounds =
            post::CompoundVocabulary::new(case.protected_terms.iter().map(String::as_str));
        let mut actions = Vec::new();
        let mut rendered = Vec::new();
        let mut trace = Vec::new();
        for line in case.text.split('\n') {
            if line.trim().is_empty() {
                rendered.push(line.to_owned());
                actions.push(Vec::new());
                continue;
            }
            match model.line(
                line,
                case.asr.unwrap_or(args.asr),
                case.casual.unwrap_or(args.casual),
                (&terms, &compounds),
                deadline,
            ) {
                Ok((text, tags)) if Instant::now() < deadline => {
                    rendered.push(text);
                    actions.push(tags);
                }
                result => {
                    trace.push(match result {
                        Err(e) => e,
                        _ => "cleanup deadline expired".into(),
                    });
                    break;
                }
            }
        }
        let rendered = if trace.is_empty() {
            pipeline::finish(&rendered.join("\n"))
        } else {
            actions.clear();
            case.text
        };
        serde_json::to_writer(
            &mut out,
            &Answer {
                id: case.id,
                rendered,
                actions,
                trace,
                latency_ms: started.elapsed().as_secs_f64() * 1000.,
            },
        )?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}

/// Non-macOS hosts have their own command trees; intercept this offline
/// command before their GUI, model discovery, and device initialization.
#[cfg(not(target_os = "macos"))]
pub(crate) fn try_run() -> Option<color_eyre::eyre::Result<()>> {
    use clap::Parser;
    let argv: Vec<_> = std::env::args_os().collect();
    if argv.get(1).is_none_or(|s| s != "dev") || argv.get(2).is_none_or(|s| s != "cleanup-eval") {
        return None;
    }
    #[derive(Parser)]
    #[command(name = "hex dev cleanup-eval")]
    struct Cli {
        #[command(flatten)]
        args: Args,
    }
    let cli = Cli::parse_from(std::iter::once(argv[0].clone()).chain(argv.into_iter().skip(3)));
    Some(run(&cli.args))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        args: Args,
    }

    #[test]
    fn cleanup_eval_retains_pure_and_rejects_retired_guards() {
        let cli = Cli::try_parse_from(["cleanup-eval", "--model-dir", "checkpoint"]).unwrap();
        assert_eq!(cli.args._guard_mode, "pure");
        for mode in ["shipped", "guarded"] {
            assert!(
                Cli::try_parse_from([
                    "cleanup-eval",
                    "--model-dir",
                    "checkpoint",
                    "--guard-mode",
                    mode
                ])
                .is_err()
            );
        }
    }
}
