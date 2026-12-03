// Runs the production ONNX loader, fold and tensor reader without the desktop.
#[allow(dead_code)]
#[path = "../../src/dictation/cleanup/v2/onnx/model.rs"]
mod model;

use std::{path::Path, time::Instant};
use tract_linalg::multithread::Executor;

fn main() -> Result<(), String> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: cleanup-onnx-bench MODEL.int8.onnx")?;
    let loaded = model::Loaded::with_heads(
        Path::new(&path),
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
            model::run_heads_with_executor(&loaded, &ids, &[5, 8, 4, 11], Executor::SingleThread)?;
        let parallel = model::run_heads_with_executor(&loaded, &ids, &[5, 8, 4, 11], pool.clone())?;
        let bits_equal = reference
            .iter()
            .flatten()
            .zip(parallel.iter().flatten())
            .all(|(a, b)| a.to_bits() == b.to_bits());
        if !bits_equal {
            return Err(format!("non-bit-identical outputs at T={n}"));
        }
        for _ in 0..5 {
            std::hint::black_box(model::run_heads_with_executor(
                &loaded,
                &ids,
                &[5, 8, 4, 11],
                pool.clone(),
            )?);
        }
        let mut times = Vec::new();
        for _ in 0..50 {
            let t = Instant::now();
            std::hint::black_box(model::run_heads_with_executor(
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
