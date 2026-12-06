//! H2 + H4 Hardware Physics Verification Benchmark for `crates/hex-typing`.

use hex_typing::ffi::HxHxnmHandle;
use hex_typing::hextm::HextmV3;
use hex_typing::hxkg::Hxkg;
use hex_typing::hxnm::{
    Hxnm, HxnmState, Kernel, StateRing, build_synthetic_hxnm_v1, has_aarch64_sdot,
};
use hex_typing::mmap::ReadOnlyMmap;
use std::hint::black_box;
use std::path::PathBuf;
use std::time::Instant;

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn summarize_us(samples_ns: &mut [u64]) -> (f64, f64, f64) {
    samples_ns.sort_unstable();
    let us: Vec<f64> = samples_ns.iter().map(|&n| n as f64 / 1_000.0).collect();
    (
        percentile(&us, 0.50),
        percentile(&us, 0.95),
        percentile(&us, 0.99),
    )
}

fn summarize_ms(samples_ns: &mut [u64]) -> (f64, f64, f64) {
    samples_ns.sort_unstable();
    let ms: Vec<f64> = samples_ns.iter().map(|&n| n as f64 / 1_000_000.0).collect();
    (
        percentile(&ms, 0.50),
        percentile(&ms, 0.95),
        percentile(&ms, 0.99),
    )
}

fn main() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("repo root");

    println!("=== Hex Mobile Typing H2 + H4 Hardware Physics Benchmark ===");
    println!(
        "arch={} aarch64_sdot={}",
        std::env::consts::ARCH,
        has_aarch64_sdot()
    );

    // 1. Memory & struct layout verification.
    let state_bytes = core::mem::size_of::<HxnmState>();
    let ring_bytes = core::mem::size_of::<StateRing>();
    let view_bytes = core::mem::size_of::<Hxnm<'static>>();
    let ffi_handle_bytes = core::mem::size_of::<HxHxnmHandle>();
    println!(
        "memory: HxnmState={} B | StateRing={} B ({:.2} KiB) | HxnmView={} B | HxHxnmHandle={} B ({:.3} MiB)",
        state_bytes,
        ring_bytes,
        ring_bytes as f64 / 1024.0,
        view_bytes,
        ffi_handle_bytes,
        ffi_handle_bytes as f64 / (1024.0 * 1024.0)
    );
    assert!(
        ffi_handle_bytes < 200 * 1024,
        "dirty handle must stay <0.2 MB"
    );

    // 2. Write deterministic 2.25 MiB synthetic HXNM v1 image to temp file and mmap read-only.
    let tmp_path =
        std::env::temp_dir().join(format!("hex-typing-bench-{}.hxnm", std::process::id()));
    let hxnm_bytes = build_synthetic_hxnm_v1(0x4845_5832_3032_3631, "en", false);
    assert_eq!(
        hxnm_bytes.len(),
        2_359_296,
        "HXNM v1 f32-scale image must be exact 2.25 MiB (144 x 16 KB)"
    );
    std::fs::write(&tmp_path, &hxnm_bytes).expect("write temp hxnm");

    // 2a. Cold mmap + header validation benchmark.
    let mut mmap_samples = Vec::with_capacity(500);
    for _ in 0..500 {
        let t0 = Instant::now();
        let mapped = ReadOnlyMmap::open(&tmp_path).expect("mmap hxnm");
        let model = Hxnm::open(black_box(&mapped)).expect("validate hxnm");
        black_box(model.byte_len());
        mmap_samples.push(t0.elapsed().as_nanos() as u64);
    }
    let (m50, m95, m99) = summarize_us(&mut mmap_samples);
    println!(
        "hxnm.cold_mmap_validate ({} B / {:.2} MiB): p50={:.2} us | p95={:.2} us | p99={:.2} us",
        hxnm_bytes.len(),
        hxnm_bytes.len() as f64 / (1024.0 * 1024.0),
        m50,
        m95,
        m99
    );

    let mapped = ReadOnlyMmap::open(&tmp_path).expect("mmap hxnm");
    let model_neon = Hxnm::open(&mapped)
        .expect("open hxnm")
        .with_kernel(Kernel::Neon);
    let model_scalar = Hxnm::open(&mapped)
        .expect("open hxnm")
        .with_kernel(Kernel::Scalar);

    // 2b. Bit-exact equivalence check between NEON sdot and Scalar across multi-step sequence.
    let mut st_neon = HxnmState::zeroed();
    let mut st_scalar = HxnmState::zeroed();
    model_neon.init_state(&mut st_neon);
    model_scalar.init_state(&mut st_scalar);
    assert_eq!(st_neon.query, st_scalar.query);

    let seq = [0u32, 14, 287, 5, 1999, 42, 18_432, 20_511];
    for &w in &seq {
        let prev_n = st_neon;
        let prev_s = st_scalar;
        model_neon.step(&prev_n, w, &mut st_neon);
        model_scalar.step(&prev_s, w, &mut st_scalar);
        assert_eq!(st_neon.h1, st_scalar.h1, "h1 mismatch at word {w}");
        assert_eq!(st_neon.c1, st_scalar.c1, "c1 mismatch at word {w}");
        assert_eq!(st_neon.h2, st_scalar.h2, "h2 mismatch at word {w}");
        assert_eq!(st_neon.c2, st_scalar.c2, "c2 mismatch at word {w}");
        assert_eq!(st_neon.query, st_scalar.query, "query mismatch at word {w}");
    }
    println!("hxnm.bit_exact_neon_vs_scalar: PASS (8 steps, h1/c1/h2/c2/q 100% identical)");

    // 2c. Benchmark score_candidates(K=32) (0 recurrent steps).
    let mut cands32 = [0u32; 32];
    for (i, slot) in cands32.iter_mut().enumerate() {
        *slot = (i as u32 * 313 + 7) % 20_000;
    }
    for _ in 0..500 {
        black_box(model_neon.score_candidates(black_box(&st_neon.query), black_box(&cands32)));
    }
    let mut rescore_samples = Vec::with_capacity(5_000);
    for _ in 0..5_000 {
        let t0 = Instant::now();
        let out = model_neon.score_candidates(black_box(&st_neon.query), black_box(&cands32));
        black_box(out);
        rescore_samples.push(t0.elapsed().as_nanos() as u64);
    }
    let (r50, r95, r99) = summarize_us(&mut rescore_samples);
    println!(
        "hxnm.score_candidates(K=32): p50={:.3} us | p95={:.3} us | p99={:.3} us",
        r50, r95, r99
    );

    // 2d. Benchmark Space commit step() (1 step of 2x384 CIFG-LSTM + head projection).
    let mut ring = StateRing::new();
    let mut slot = ring.reset_with_model(&model_neon, Some(0));
    for i in 0..200u32 {
        slot = ring.push_step(&model_neon, slot, 1 + (i % 5000)).unwrap();
    }
    let mut step_samples = Vec::with_capacity(2_000);
    for i in 0..2_000u32 {
        let wid = 1 + ((i * 73) % 19_999);
        let t0 = Instant::now();
        slot = ring
            .push_step(black_box(&model_neon), black_box(slot), black_box(wid))
            .unwrap();
        step_samples.push(t0.elapsed().as_nanos() as u64);
    }
    let (s50, s95, s99) = summarize_ms(&mut step_samples);
    println!(
        "hxnm.step(2x384 CIFG-LSTM):  p50={:.4} ms | p95={:.4} ms | p99={:.4} ms",
        s50, s95, s99
    );

    // 2e. Benchmark next_word_top_k(V=20000, K=3).
    let mut top3 = [(0u32, 0i32); 3];
    for _ in 0..200 {
        black_box(model_neon.next_word_top_k(black_box(&st_neon.query), 3, &mut top3));
    }
    let mut next_samples = Vec::with_capacity(2_000);
    for _ in 0..2_000 {
        let t0 = Instant::now();
        let n = model_neon.next_word_top_k(black_box(&st_neon.query), 3, &mut top3);
        black_box((n, top3));
        next_samples.push(t0.elapsed().as_nanos() as u64);
    }
    let (n50, n95, n99) = summarize_ms(&mut next_samples);
    println!(
        "hxnm.next_word_top_k(20k,3): p50={:.4} ms | p95={:.4} ms | p99={:.4} ms",
        n50, n95, n99
    );

    // 2f. Benchmark 6-candidate 2-word causal retroactive repair.
    let retro_cands = [12u32, 48, 109, 512, 2048, 8192];
    for _ in 0..100 {
        black_box(model_neon.score_retroactive_2word(&st_neon, &retro_cands, 77));
    }
    let mut retro_samples = Vec::with_capacity(1_000);
    for i in 0..1_000u32 {
        let curr = 1 + (i % 5000);
        let t0 = Instant::now();
        let res = model_neon.score_retroactive_2word(
            black_box(&st_neon),
            black_box(&retro_cands),
            black_box(curr),
        );
        black_box(res);
        retro_samples.push(t0.elapsed().as_nanos() as u64);
    }
    let (x50, x95, x99) = summarize_ms(&mut retro_samples);
    println!(
        "hxnm.retro_2word(M=6):       p50={:.4} ms | p95={:.4} ms | p99={:.4} ms",
        x50, x95, x99
    );

    let _ = std::fs::remove_file(&tmp_path);

    // 3. Real `en.hextm` v3 & `en.hxkg` v1 zero-copy verification!
    let hextm_path = repo_root.join("ios/HEXKeyboard/TypingModel/en.hextm");
    let hxkg_path = repo_root.join("ios/HEXKeyboard/TypingModel/en.hxkg");

    let hextm_mmap = ReadOnlyMmap::open(&hextm_path).expect("mmap real en.hextm");
    let tm = HextmV3::open(&hextm_mmap).expect("parse real en.hextm v3");
    let id_the = tm.word_id("the").expect("word_id('the')");
    let id_of = tm.word_id("of").expect("word_id('of')");
    let id_dont = tm.word_id("don't").expect("word_id(\"don't\")");
    let cost_of_the = tm.bigram_cost(id_of, id_the).expect("bigram('of','the')");
    let mut next3 = [0u32; 3];
    let n_next = tm.top_next_words(id_of, &mut next3);
    let next_words: Vec<String> = next3[..n_next]
        .iter()
        .filter_map(|&w| tm.word_string(w))
        .collect();
    println!(
        "en.hextm v3: bytes={} words={} bigrams={} lang={} | 'the'={} 'don\\'t'={} cost('of'->'the')={:.3} nats | next('of')={:?}",
        tm.byte_len(),
        tm.word_count(),
        tm.bigram_count(),
        tm.language(),
        id_the,
        id_dont,
        cost_of_the,
        next_words
    );

    let hxkg_mmap = ReadOnlyMmap::open(&hxkg_path).expect("mmap real en.hxkg");
    let kg = Hxkg::open(&hxkg_mmap).expect("parse real en.hxkg v1");
    let g_e = kg.entry('e').expect("gaussian for 'e'");
    let tap_e = kg.tap_cost_for_char('e', (102.0, 22.0), (100.0, 20.0), (38.0, 50.0));
    println!(
        "en.hxkg  v1: bytes={} keys={} nu_0={:.1} | 'e'=({:+.4},{:+.4}, sx={:.4}, sy={:.4}, rho={:+.4}) tap_cost={:.4}",
        kg.byte_len(),
        kg.key_count(),
        kg.nu_0(),
        g_e.mu_x,
        g_e.mu_y,
        g_e.sigma_x,
        g_e.sigma_y,
        g_e.rho,
        tap_e
    );

    // 4. H4 Staticlib size & symbol hygiene verification.
    if let Ok(exe) = std::env::current_exe()
        && let Some(release_dir) = exe.parent()
    {
        let staticlib = release_dir.join("libhex_typing.a");
        if staticlib.exists() {
            let pid = std::process::id();
            let tmp = std::env::temp_dir();
            let raw_len = std::fs::metadata(&staticlib).map(|m| m.len()).unwrap_or(0);

            let stripped_a = tmp.join(format!("libhex_typing_strip_{pid}.a"));
            let _ = std::fs::copy(&staticlib, &stripped_a);
            let _ = std::process::Command::new("strip")
                .arg("-S")
                .arg(&stripped_a)
                .status();
            let stripped_archive_len = std::fs::metadata(&stripped_a).map(|m| m.len()).unwrap_or(0);

            let ar_list = std::process::Command::new("ar")
                .arg("-t")
                .arg(&stripped_a)
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            let members: Vec<&str> = ar_list.lines().filter(|s| s.ends_with(".o")).collect();
            let crate_obj_bytes: u64 = members
                .iter()
                .filter(|m| m.starts_with("hex_typing"))
                .map(|m| {
                    let out = std::process::Command::new("ar")
                        .args(["-p", stripped_a.to_str().unwrap_or(""), m])
                        .output()
                        .ok();
                    out.map_or(0, |o| o.stdout.len() as u64)
                })
                .sum();

            let probe_c = tmp.join(format!("hx_probe_{pid}.c"));
            let probe_dylib = tmp.join(format!("libhx_probe_{pid}.dylib"));
            let header = manifest_dir.join("include/hex_typing.h");
            let c_src = format!(
                "#include \"{}\"\nconst void *hx_api[] = {{ (const void *)hx_typing_version, (const void *)hx_hxnm_open_bytes, (const void *)hx_hxnm_close, (const void *)hx_hxnm_reset, (const void *)hx_hxnm_score_candidates, (const void *)hx_hxnm_step, (const void *)hx_hxnm_next_words, (const void *)hx_hxnm_retro_score }};\n",
                header.display()
            );
            let _ = std::fs::write(&probe_c, c_src);
            let status = std::process::Command::new("clang")
                .args([
                    "-Os",
                    "-dynamiclib",
                    "-Wl,-dead_strip",
                    "-Wl,-exported_symbol,_hx_api",
                ])
                .arg(&probe_c)
                .arg(&stripped_a)
                .arg("-o")
                .arg(&probe_dylib)
                .status();
            assert!(
                status.is_ok_and(|s| s.success()),
                "C FFI dylib link against libhex_typing.a must succeed"
            );
            let _ = std::process::Command::new("strip")
                .arg("-x")
                .arg(&probe_dylib)
                .status();
            let linked_len = std::fs::metadata(&probe_dylib)
                .map(|m| m.len())
                .unwrap_or(0);

            let nm_out = std::process::Command::new("nm")
                .arg("-u")
                .arg(&probe_dylib)
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            let undefs: Vec<&str> = nm_out
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            for banned in ["fork", "execlp", "execve", "prctl", "dlopen", "system"] {
                assert!(
                    !undefs.iter().any(|u| u.contains(banned)),
                    "forbidden symbol {banned} found in {undefs:?}"
                );
            }

            println!(
                "h4.staticlib: hex_typing_lto_obj={} B ({:.1} KiB) | linked_dead_stripped={} B ({:.1} KiB) | stripped_archive_with_builtins={} B ({:.1} KiB, {} .o) | raw_a={} B ({:.1} KiB)",
                crate_obj_bytes,
                crate_obj_bytes as f64 / 1024.0,
                linked_len,
                linked_len as f64 / 1024.0,
                stripped_archive_len,
                stripped_archive_len as f64 / 1024.0,
                members.len(),
                raw_len,
                raw_len as f64 / 1024.0,
            );
            println!("h4.undef_imports: {:?}", undefs);

            for p in [&stripped_a, &probe_c, &probe_dylib] {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}
