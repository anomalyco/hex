# Cleanup ONNX benchmark

This small binary compiles the production ONNX loader, fold, executor scope,
and tensor reader directly, without the desktop app. It pins Tract to 0.23.11.

```sh
cargo run --release --locked \
  --manifest-path tools/cleanup-onnx-bench/Cargo.toml \
  -- /path/to/cleanup_tagger_v2.int8.onnx
```

Use a Linux x86_64 worker for the Linux latency gate. The binary requires
exactly 44 folded projections. For T=32, 64, 200, and 256 it checks bit-identical
four-head outputs against a single-thread executor, performs five warmups,
then reports p50/p95 over 50 four-thread runs as NDJSON. Loading/optimization
and thread-pool creation are outside measured time. Each input repeats a
fixed token sequence and includes CLS/SEP.

These synthetic lengths measure inference cost and executor parity, not
cleanup quality. Real transcript parity uses the ignored model fixture test
in `src/dictation/cleanup/v2/real_model_tests.rs`.

## Verification recorded for this change

- macOS locked Clippy: passed.
- Cleanup nextest filter: 192 passed.
- Core ML CPU-only real v2 fixture: 400/400 words agree on all four heads;
  40/40 rendered lines match; median 2.725 ms and p95 6.222 ms across the
  fixture's mixed lengths. A 400-word input took 40.162 ms.
- Standalone benchmark: compile-checked.
- Linux four-thread timing and bitwise parity: **not measured yet**. The build
  scheduler rejected this repository's new benchmark package before execution.
- Repository-wide `scripts/check cleanup`: formatting passed, then code shape
  stopped on five pre-existing files above its 1,500-line hard cap. Focused
  nextest was run separately. Changed sources are below 800 non-test lines.
- No trained schema-3 model was available. Schema-3 verification uses synthetic
  emissions and CRF reference enumeration; it is not model-quality evidence.