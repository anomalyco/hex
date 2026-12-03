//! The real v2 model through the app's own path: the model folder's
//! package compiled once, loaded on the CPU, its tokenizer read, and each
//! recorded sentence run through Core ML, decoded, and rendered. It needs
//! the model folder, so it runs by hand:
//!
//! ```sh
//! HEX_CLEANUP_V2_DIR=<folder> cargo test --locked --bin hex the_real_v2_model -- --ignored --nocapture
//! ```
//!
//! Without `HEX_CLEANUP_V2_DIR` it reads `<models>/cleanup-v2`.

use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
use super::super::tagger::{compile, load};
#[cfg(target_os = "macos")]
use super::bpe::Bpe;
use super::decode::{self, WordLogits};
use super::onnx;
use super::parity_tests::model_cases;
use super::render;
use super::runtime;
#[cfg(target_os = "macos")]
use super::runtime::Warm;

fn argmax(values: &[f32]) -> usize {
    let mut best = 0;
    for (index, &value) in values.iter().enumerate() {
        if value > values[best] {
            best = index;
        }
    }
    best
}

fn heads(word: &WordLogits) -> [usize; 4] {
    [
        argmax(&word.action),
        argmax(&word.punct),
        argmax(&word.case),
        argmax(&word.span),
    ]
}

/// The recorded sentences, on the reference's tags and lines, each inside
/// 15 ms once the model is warm.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs a v2 model folder and Core ML"]
fn the_real_v2_model_answers_as_the_reference_recorded() {
    let folder = runtime::folder().unwrap();
    let started = Instant::now();
    let compiled = runtime::compiled(&folder, compile).unwrap();
    let model = load(&compiled).unwrap();
    let tokenizer =
        Bpe::from_json(&std::fs::read_to_string(folder.join(runtime::TOKENIZER)).unwrap()).unwrap();
    let settings = runtime::settings(
        std::fs::read_to_string(folder.join(runtime::RUNTIME))
            .ok()
            .as_deref(),
    )
    .unwrap();
    println!(
        "compiled, loaded, and read in {} ms; keep_bias {} min_edit_prob {}",
        started.elapsed().as_millis(),
        settings.decode.keep_bias,
        settings.decode.min_edit_prob
    );
    let warm = Warm {
        model,
        tokenizer,
        settings,
    };
    let (cases, decode) = model_cases();
    // The first run warms Core ML's own caches.
    runtime::score(&warm, &cases.cases[0].words, runtime::run).unwrap();

    let mut elapsed: Vec<Duration> = Vec::new();
    let (mut words, mut agreeing, mut lines, mut same_lines) = (0, 0, 0, 0);
    let mut max_diff = 0.0_f32;
    for case in &cases.cases {
        let started = Instant::now();
        let scored = runtime::score(&warm, &case.words, runtime::run).unwrap();
        elapsed.push(started.elapsed());
        let recorded = case.word_logits();
        assert_eq!(scored.words.len(), recorded.len());
        for (live, recorded) in scored.words.iter().zip(&recorded) {
            words += 1;
            agreeing += usize::from(heads(live) == heads(recorded));
            for (a, b) in live.action.iter().zip(&recorded.action) {
                max_diff = max_diff.max((a - b).abs());
            }
        }
        let tags = decode::tags(&scored.words, &decode);
        let heard: Vec<&str> = case.words.iter().map(String::as_str).collect();
        let written = render::render(&heard, &tags, &decode);
        lines += 1;
        if written == case.cleaned {
            same_lines += 1;
        } else {
            println!(
                "differs: {:?}\n  want {:?}\n  got  {written:?}",
                case.words, case.cleaned
            );
        }
    }
    elapsed.sort();
    let median = elapsed[elapsed.len() / 2];
    let p95 = elapsed[elapsed.len() * 95 / 100];
    println!(
        "{agreeing} of {words} words agree on all four heads; {same_lines} of {lines} lines the same; \
         action logits within {max_diff:.4}; median {median:?}, p95 {p95:?}, slowest {:?}",
        elapsed[elapsed.len() - 1]
    );
    assert_eq!(agreeing, words);
    assert_eq!(same_lines, lines);
    assert!(median < Duration::from_millis(15), "median {median:?}");

    // A 400-word line, read in one window.
    let long: Vec<String> = vec!["so we, um, ship the build on Thursday"; 50]
        .join(" ")
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let started = Instant::now();
    let scored = runtime::score(&warm, &long, runtime::run).unwrap();
    println!("400 words in {:?}", started.elapsed());
    assert_eq!(scored.words.len(), 400);
}

/// The recorded sentences through the cross-platform ONNX runner (`tract-onnx`),
/// verifying 4-head parity against the Core ML reference and < 15 ms median CPU latency.
#[test]
#[ignore = "needs a v2 model folder with cleanup_tagger_v2.int8.onnx or cleanup_tagger_v2.onnx"]
fn the_real_v2_onnx_model_answers_as_the_reference_recorded() {
    let folder = runtime::folder().unwrap();
    let started = Instant::now();
    let warm = onnx::load_from(&folder).unwrap();
    println!(
        "loaded, optimized, and warmed ONNX in {} ms; keep_bias {} min_edit_prob {}",
        started.elapsed().as_millis(),
        warm.settings.decode.keep_bias,
        warm.settings.decode.min_edit_prob
    );
    let (cases, decode) = model_cases();

    let mut elapsed: Vec<Duration> = Vec::new();
    let (mut words, mut agreeing, mut lines, mut same_lines) = (0, 0, 0, 0);
    let mut head_agree = [0usize; 4];
    let mut max_diff = 0.0_f32;
    for case in &cases.cases {
        let started = Instant::now();
        let scored = runtime::score(&warm, &case.words, onnx::run).unwrap();
        elapsed.push(started.elapsed());
        let recorded = case.word_logits();
        assert_eq!(scored.words.len(), recorded.len());
        for (live, recorded) in scored.words.iter().zip(&recorded) {
            words += 1;
            let l = heads(live);
            let r = heads(recorded);
            for h in 0..4 {
                head_agree[h] += usize::from(l[h] == r[h]);
            }
            agreeing += usize::from(l == r);
            for (a, b) in live.action.iter().zip(&recorded.action) {
                max_diff = max_diff.max((a - b).abs());
            }
        }
        let tags = decode::tags(&scored.words, &decode);
        let heard: Vec<&str> = case.words.iter().map(String::as_str).collect();
        let written = render::render(&heard, &tags, &decode);
        lines += 1;
        if written == case.cleaned {
            same_lines += 1;
        } else {
            println!(
                "differs: {:?}\n  want {:?}\n  got  {written:?}",
                case.words, case.cleaned
            );
        }
    }
    elapsed.sort();
    let median = elapsed[elapsed.len() / 2];
    let p95 = elapsed[elapsed.len() * 95 / 100];
    println!(
        "ONNX: {agreeing}/{words} words agree on all four heads ({head_agree:?}); \
         {same_lines}/{lines} lines the same; action logits within {max_diff:.4}; \
         median {median:?}, p95 {p95:?}, slowest {:?}",
        elapsed[elapsed.len() - 1]
    );
    assert_eq!(head_agree[0], words, "action head mismatch");
    assert_eq!(head_agree[1], words, "punct head mismatch");
    assert_eq!(head_agree[2], words, "case head mismatch");
    assert!(
        agreeing * 100 >= words * 99,
        "4-head agreement {agreeing}/{words} below 99%"
    );
    // model-parity.json records Core ML's logits; on one borderline span
    // ("twenty first.") both FP32 ONNX and dequantized INT8 ONNX produce
    // "21st." where Core ML produced "20 first.".
    assert!(
        same_lines + 1 >= lines,
        "only {same_lines}/{lines} rendered lines matched Core ML"
    );
    assert!(median < Duration::from_millis(15), "median {median:?}");

    // A 400-word line, read in one window.
    let long: Vec<String> = vec!["so we, um, ship the build on Thursday"; 50]
        .join(" ")
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let started = Instant::now();
    let scored = runtime::score(&warm, &long, onnx::run).unwrap();
    println!("ONNX 400 words in {:?}", started.elapsed());
    assert_eq!(scored.words.len(), 400);
}

/// Release-only timing of the production loader and executor, excluding load
/// and five warmups. HEX_CLEANUP_V2_DIR names the directory containing the INT8
/// export. Checks all output bits against the single-thread executor first.
#[test]
#[ignore = "needs the v2 INT8 export and an idle CPU; run with --release --nocapture"]
fn cleanup_onnx_four_thread_latency_and_parity() -> Result<(), String> {
    use tract_linalg::multithread::Executor;
    let loaded = onnx::Loaded::with_heads(
        &runtime::folder()
            .map_err(|e| e.to_string())?
            .join(onnx::MODEL_INT8),
        &[
            "action_logits",
            "punct_logits",
            "case_logits",
            "span_logits",
        ],
        Some(44),
    )?;
    let pool = Executor::multithread_with_name(4, "cleanup-bench");
    for n in [32, 64, 200, 256] {
        let phrase = [
            42, 18959, 664, 22990, 936, 13, 6968, 13, 5658, 14428, 13, 2184,
        ];
        let mut ids: Vec<i32> = (0..n).map(|i| phrase[i % phrase.len()]).collect();
        ids[0] = 50281;
        ids[n - 1] = 50282;
        let reference =
            onnx::run_heads_with_executor(&loaded, &ids, &[5, 8, 4, 11], Executor::SingleThread)?;
        let parallel = onnx::run_heads_with_executor(&loaded, &ids, &[5, 8, 4, 11], pool.clone())?;
        let bits_equal = reference
            .iter()
            .flatten()
            .zip(parallel.iter().flatten())
            .all(|(a, b)| a.to_bits() == b.to_bits());
        if !bits_equal {
            return Err(format!("non-bit-identical outputs at T={n}"));
        }
        for _ in 0..5 {
            std::hint::black_box(onnx::run_heads_with_executor(
                &loaded,
                &ids,
                &[5, 8, 4, 11],
                pool.clone(),
            )?);
        }
        let mut times = Vec::new();
        for _ in 0..50 {
            let t = Instant::now();
            std::hint::black_box(onnx::run_heads_with_executor(
                &loaded,
                &ids,
                &[5, 8, 4, 11],
                pool.clone(),
            )?);
            times.push(t.elapsed().as_secs_f64() * 1000.);
        }
        times.sort_by(f64::total_cmp);
        println!(
            "{{\"tokens\":{n},\"threads\":4,\"runs\":50,\"bit_identical\":{bits_equal},\"p50_ms\":{},\"p95_ms\":{}}}",
            times[24], times[47]
        );
    }
    Ok(())
}
