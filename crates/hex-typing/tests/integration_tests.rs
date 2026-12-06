use hex_typing::ffi::{
    HX_TYPING_ABI_VERSION, HX_TYPING_ERR_INVALID_ARG, HX_TYPING_ERR_NULL, HX_TYPING_OK,
    hx_hxnm_close, hx_hxnm_next_words, hx_hxnm_open_bytes, hx_hxnm_reset, hx_hxnm_retro_score,
    hx_hxnm_score_candidates, hx_hxnm_step, hx_typing_version,
};
use hex_typing::hextm::{Hextm, HextmV3, HextmV4, HextmV4Builder, SENTENCE_START_TOKEN};
use hex_typing::hxkg::{HXKG_EXPECTED_V1_BYTES, Hxkg};
use hex_typing::hxnm::{
    HXNM_PAGE_BYTES, Hxnm, HxnmState, Kernel, SIGMOID_LUT_Q14, StateRing, TANH_LUT_Q14,
    build_synthetic_hxnm_v1,
};
use hex_typing::mmap::ReadOnlyMmap;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

#[test]
fn real_en_hextm_v3_loads_zero_copy_and_queries_accurately() {
    let path = repo_root().join("ios/HEXKeyboard/TypingModel/en.hextm");
    let mapped = ReadOnlyMmap::open(&path).expect("mmap real en.hextm");
    assert_eq!(mapped.len(), 3_594_473);

    let tm = HextmV3::open(&mapped).expect("parse real en.hextm v3");
    assert_eq!(tm.language(), "en");
    assert_eq!(tm.word_count(), 100_357);
    assert_eq!(tm.bigram_count(), 370_647);
    assert!(tm.alphabet().apostrophe_code().is_some());

    // Round-trip word_id(word_string(i)) across boundary and interior words.
    for idx in [0u32, 1, 2, 17, 512, 4_096, 25_000, 75_000, 100_355, 100_356] {
        let w = tm.word_string(idx).expect("decode word");
        assert!(!w.is_empty());
        assert_eq!(
            tm.word_id(&w),
            Some(idx),
            "roundtrip failed for {w} at {idx}"
        );
    }

    let id_of = tm.word_id("of").expect("of");
    let id_the = tm.word_id("the").expect("the");
    let id_dont = tm.word_id("don't").expect("don't");
    assert!(tm.unigram_cost(id_the).unwrap() < tm.unigram_cost(id_dont).unwrap());

    let pair_cost = tm.bigram_cost(id_of, id_the).expect("bigram 'of the'");
    let backoff_cost = 0.92 + tm.unigram_cost(id_the).unwrap();
    assert!(
        pair_cost < backoff_cost,
        "'of the' bigram ({pair_cost}) must beat unigram backoff ({backoff_cost})"
    );
    assert_eq!(tm.stupid_backoff_cost(Some(id_of), id_the), Some(pair_cost));

    let mut next3 = [0u32; 3];
    let n = tm.top_next_words(id_of, &mut next3);
    assert_eq!(n, 3);
    let top_strs: Vec<String> = next3.iter().filter_map(|&w| tm.word_string(w)).collect();
    assert!(
        top_strs.iter().any(|s| s == "the"),
        "expected 'the' among top followers of 'of', got {top_strs:?}"
    );

    // Unified Hextm::open must dispatch to V3 cleanly.
    assert!(matches!(Hextm::open(&mapped), Ok(Hextm::V3(_))));
}

#[test]
fn hextm_v4_roundtrip_mkn_backoff_trigrams_and_missed_space_joins() {
    let mut b = HextmV4Builder::new("en", "abcdefghijklmnopqrstuvwxyz'é");
    b.set_base_char('é', 'e');

    let unigrams = [
        ("the", 5000),
        ("dog", 400),
        ("cat", 380),
        ("barked", 120),
        ("give", 600),
        ("me", 900),
        ("two", 500),
        ("too", 480),
        ("to", 4000),
        ("minutes", 300),
        ("in", 2500),
        ("a", 3000),
        ("lot", 450),
        ("of", 3200),
        ("course", 350),
        ("don't", 800),
        ("know", 850),
        ("café", 90),
        ("rareword", 5),
    ];
    let bigrams = [
        (SENTENCE_START_TOKEN, "the", 900),
        (SENTENCE_START_TOKEN, "give", 250),
        (SENTENCE_START_TOKEN, "don't", 180),
        ("the", "dog", 420),
        ("the", "cat", 390),
        ("the", "minutes", 40),
        ("dog", "barked", 110),
        ("give", "me", 520),
        ("me", "two", 45),
        ("me", "too", 50),
        ("me", "to", 60),
        ("two", "minutes", 180),
        ("in", "the", 800),
        ("a", "lot", 360),
        ("of", "course", 310),
        ("don't", "know", 540),
    ];
    b.fit_mkn_from_counts(&unigrams, &bigrams);

    // Conversational trigrams resolving "give me two/too/to"
    b.add_trigram_q3("give", "me", "two", 10); // 1.25 nats
    b.add_trigram_q3("give", "me", "too", 36); // 4.50 nats
    b.add_trigram_q3("give", "me", "to", 40); // 5.00 nats
    b.add_trigram_q3(SENTENCE_START_TOKEN, "give", "me", 9);

    // Missed-space join table
    b.add_missed_space_join_q3("in", "the", 18);
    b.add_missed_space_join_q3("a", "lot", 22);
    b.add_missed_space_join_q3("of", "course", 24);
    b.add_missed_space_join_q3("don't", "know", 20);

    let bytes = b.build().expect("build hextm v4");
    let v4 = HextmV4::open(&bytes).expect("open hextm v4");
    assert_eq!(v4.language(), "en");
    assert_eq!(v4.sentence_start_id(), 0);
    assert_eq!(v4.word_id(SENTENCE_START_TOKEN), Some(0));
    assert_eq!(v4.word_string(0).as_deref(), Some("<s>"));

    // Verify front-coded 4-word lexicon round-trip for every word including accented 'café' and "don't".
    for &(w, _) in &unigrams {
        let wid = v4.word_id(w).unwrap_or_else(|| panic!("missing word {w}"));
        assert!(wid > 0 && wid < 20_000);
        assert_eq!(v4.word_string(wid).as_deref(), Some(w));
    }
    let e_accent = v4.alphabet().encode_char('é').unwrap();
    let e_base = v4.alphabet().encode_char('e').unwrap();
    assert_eq!(v4.alphabet().base_code(e_accent), e_base);

    // Verify MKN backoff alpha(u): "the" has heavy outgoing counts -> substantial backoff penalty,
    // while "rareword" has 0 outgoing bigrams -> alpha("rareword") == 0.0 nats!
    let id_the = v4.word_id("the").unwrap();
    let id_dog = v4.word_id("dog").unwrap();
    let id_give = v4.word_id("give").unwrap();
    let id_rare = v4.word_id("rareword").unwrap();
    assert!(
        v4.backoff_alpha(id_the).unwrap() > 1.0,
        "expected strong MKN backoff penalty after 'the', got {:?}",
        v4.backoff_alpha(id_the)
    );
    assert_eq!(v4.backoff_alpha_q3(id_rare), Some(0));
    assert!(
        v4.mkn_bigram_cost(Some(id_the), id_dog).unwrap()
            < v4.mkn_bigram_cost(Some(id_the), id_give).unwrap(),
        "observed 'the dog' must beat ungrammatical unseen 'the give'"
    );

    // Verify Interpolated MKN distribution normalization: sum_w exp(-cost(w | u)) ~= 1.0!
    let mut prob_sum = 0.0f64;
    for wid in 1..(v4.word_count() as u32) {
        let c = v4.mkn_bigram_cost(Some(id_the), wid).unwrap() as f64;
        prob_sum += (-c).exp();
    }
    assert!(
        (prob_sum - 1.0).abs() < 0.12,
        "MKN distribution sum after q3 quantization should be near 1.0, got {prob_sum}"
    );

    // Verify trigram lookup & fallback in lm_cost.
    let id_me = v4.word_id("me").unwrap();
    let id_two = v4.word_id("two").unwrap();
    let id_too = v4.word_id("too").unwrap();
    let id_to = v4.word_id("to").unwrap();
    assert_eq!(v4.lm_cost(Some(id_give), Some(id_me), id_two), Some(1.25));
    assert!(
        v4.lm_cost(Some(id_give), Some(id_me), id_two).unwrap()
            < v4.lm_cost(Some(id_give), Some(id_me), id_too).unwrap()
    );
    assert!(
        v4.lm_cost(Some(id_give), Some(id_me), id_two).unwrap()
            < v4.lm_cost(Some(id_give), Some(id_me), id_to).unwrap()
    );
    assert_eq!(v4.lm_cost(Some(0), Some(id_give), id_me), Some(9.0 * 0.125));

    // Verify missed-space join table.
    let split_inthe = v4.lookup_missed_space_join("inthe").expect("inthe join");
    assert_eq!(v4.word_string(split_inthe.w1).as_deref(), Some("in"));
    assert_eq!(v4.word_string(split_inthe.w2).as_deref(), Some("the"));
    assert_eq!(split_inthe.cost_q3, 18);

    let split_dontknow = v4
        .lookup_missed_space_join("don'tknow")
        .expect("don'tknow join");
    assert_eq!(v4.word_string(split_dontknow.w1).as_deref(), Some("don't"));
    assert_eq!(v4.word_string(split_dontknow.w2).as_deref(), Some("know"));
    assert!(v4.lookup_missed_space_join("notajoin").is_none());
}

#[test]
fn real_en_hxkg_loads_and_computes_anisotropic_mahalanobis_cost() {
    let path = repo_root().join("ios/HEXKeyboard/TypingModel/en.hxkg");
    let mapped = ReadOnlyMmap::open(&path).expect("mmap real en.hxkg");
    assert_eq!(mapped.len(), HXKG_EXPECTED_V1_BYTES);

    let kg = Hxkg::open(&mapped).expect("parse real en.hxkg");
    assert_eq!(kg.key_count(), 40);
    assert!((kg.nu_0() - 30.0).abs() < 1e-5);
    for row in 0..3 {
        let p = kg.row_prior(row).expect("row prior");
        assert!(p.sigma_x > 0.10 && p.sigma_y > 0.10);
    }

    for ch in 'a'..='z' {
        let g = kg.entry(ch).unwrap_or_else(|| panic!("missing key {ch}"));
        assert!(g.sigma_x > 0.10 && g.sigma_x < 0.60);
        assert!(g.sigma_y > 0.10 && g.sigma_y < 0.60);
        assert!(g.rho >= -0.85 && g.rho <= 0.85);

        // Tap at the exact Empirical Bayes shifted mean must have 0.0 Mahalanobis cost.
        let pitch_w = 38.0;
        let pitch_h = 50.0;
        let key_x = 120.0;
        let key_y = 80.0;
        let exact_x = key_x + g.mu_x * pitch_w;
        let exact_y = key_y + g.mu_y * pitch_h;
        let zero_cost =
            kg.tap_cost_for_char(ch, (exact_x, exact_y), (key_x, key_y), (pitch_w, pitch_h));
        assert!(
            zero_cost.abs() < 1e-12,
            "expected 0 tap cost at shifted mean, got {zero_cost}"
        );

        let far_cost = kg.tap_cost_for_char(
            ch,
            (exact_x + pitch_w, exact_y + pitch_h),
            (key_x, key_y),
            (pitch_w, pitch_h),
        );
        assert!(
            far_cost > 4.0,
            "1-pitch offset should carry significant cost, got {far_cost}"
        );
    }
    assert!(kg.entry('ß').is_some());
}

#[test]
fn hxnm_luts_match_ieee_f64_reference_and_sections_are_16kb_aligned() {
    for (i, &lut_s) in SIGMOID_LUT_Q14.iter().enumerate() {
        let x = (i as f64 - 128.0) / 16.0;
        let exact_s = (16384.0 / (1.0 + (-x).exp())).round() as i16;
        assert!(
            (i32::from(lut_s) - i32::from(exact_s)).abs() <= 1,
            "sigmoid LUT mismatch at {i}: got {lut_s}, expected {exact_s}"
        );
        let lut_t = TANH_LUT_Q14[i];
        let exact_t = (16384.0 * x.tanh()).round() as i16;
        assert!(
            (i32::from(lut_t) - i32::from(exact_t)).abs() <= 1,
            "tanh LUT mismatch at {i}: got {lut_t}, expected {exact_t}"
        );
    }

    let img_f32 = build_synthetic_hxnm_v1(42, "en", false);
    assert_eq!(img_f32.len(), 2_359_296); // Exact 2.25 MiB = 144 * 16 KB
    assert!(img_f32.len().is_multiple_of(HXNM_PAGE_BYTES));
    assert!(Hxnm::open(&img_f32).is_ok());

    let img_f16 = build_synthetic_hxnm_v1(42, "en", true);
    assert_eq!(img_f16.len(), 2_326_528); // 142 * 16 KB
    assert!(img_f16.len().is_multiple_of(HXNM_PAGE_BYTES));
    assert!(Hxnm::open(&img_f16).is_ok());
}

#[test]
fn hxnm_neon_and_scalar_kernels_are_100_percent_bit_exact() {
    for use_f16 in [false, true] {
        let bytes = build_synthetic_hxnm_v1(0xDEC0_DE42, "en", use_f16);
        let neon = Hxnm::open(&bytes).unwrap().with_kernel(Kernel::Neon);
        let scalar = Hxnm::open(&bytes).unwrap().with_kernel(Kernel::Scalar);

        let mut ring_n = StateRing::new();
        let mut ring_s = StateRing::new();
        let mut slot_n = ring_n.reset_with_model(&neon, Some(0));
        let mut slot_s = ring_s.reset_with_model(&scalar, Some(0));
        assert_eq!(slot_n, slot_s);

        let words = [
            1u32, 19, 305, 42, 9999, 19_999, 20_005, 7, 88, 1024, 512, 333, 4444, 12, 65, 901, 23,
            777, 15_400, 21_234,
        ];
        let mut cands32 = [0u32; 32];
        for (i, c) in cands32.iter_mut().enumerate() {
            *c = (i as u32 * 613 + 3) % 20_500;
        }

        for &w in &words {
            let st_n = ring_n.slot(slot_n).unwrap();
            let st_s = ring_s.slot(slot_s).unwrap();
            assert_eq!(st_n.h1, st_s.h1);
            assert_eq!(st_n.c1, st_s.c1);
            assert_eq!(st_n.h2, st_s.h2);
            assert_eq!(st_n.c2, st_s.c2);
            assert_eq!(st_n.query, st_s.query);

            let sc_n = neon.score_candidates(&st_n.query, &cands32);
            let sc_s = scalar.score_candidates(&st_s.query, &cands32);
            assert_eq!(sc_n, sc_s);

            slot_n = ring_n.push_step(&neon, slot_n, w).unwrap();
            slot_s = ring_s.push_step(&scalar, slot_s, w).unwrap();
            assert_eq!(slot_n, slot_s);
        }

        // Top-K next word scan bit-exactness + BOS exclusion.
        let q_n = &ring_n.slot(slot_n).unwrap().query;
        let q_s = &ring_s.slot(slot_s).unwrap().query;
        let mut top_n = [(0u32, 0i32); 5];
        let mut top_s = [(0u32, 0i32); 5];
        assert_eq!(neon.next_word_top_k(q_n, 5, &mut top_n), 5);
        assert_eq!(scalar.next_word_top_k(q_s, 5, &mut top_s), 5);
        assert_eq!(top_n, top_s);
        assert!(top_n.iter().all(|&(wid, _)| wid != 0 && wid < 20_000));
        for w in top_n.windows(2) {
            assert!(w[0].1 >= w[1].1);
        }

        // 2-word causal retroactive repair bit-exactness + rollback ring check.
        let (_, t_minus_2_n) = ring_n.rollback_slot(1).unwrap();
        let (_, t_minus_2_s) = ring_s.rollback_slot(1).unwrap();
        let retro_cands = [11u32, 22, 333, 4444, 12_345, 19_999];
        let (rn, cn) = neon.score_retroactive_2word(t_minus_2_n, &retro_cands, 77);
        let (rs, cs) = scalar.score_retroactive_2word(t_minus_2_s, &retro_cands, 77);
        assert_eq!(cn, 6);
        assert_eq!(cs, 6);
        assert_eq!(rn, rs);

        // OOV char-trigram + suffix step bit-exactness.
        let mut oov_n = HxnmState::zeroed();
        let mut oov_s = HxnmState::zeroed();
        neon.step_oov_bytes(t_minus_2_n, b"kubernetes", &mut oov_n);
        scalar.step_oov_bytes(t_minus_2_s, b"kubernetes", &mut oov_s);
        assert_eq!(oov_n.h2, oov_s.h2);
        assert_eq!(oov_n.query, oov_s.query);
    }
}

#[test]
fn ffi_lifecycle_and_operations_work_end_to_end() {
    assert_eq!(hx_typing_version(), HX_TYPING_ABI_VERSION);
    let bytes = build_synthetic_hxnm_v1(7, "en", false);

    unsafe {
        assert!(hx_hxnm_open_bytes(core::ptr::null(), 100).is_null());
        assert!(hx_hxnm_open_bytes(bytes.as_ptr(), 64).is_null());

        let handle = hx_hxnm_open_bytes(bytes.as_ptr(), bytes.len());
        assert!(!handle.is_null());

        let mut slot = 99u32;
        assert_eq!(hx_hxnm_reset(handle, 0, &mut slot), HX_TYPING_OK);
        assert_eq!(slot, 1);

        let cands = [5u32, 10, 25, 100];
        let mut scores = [0i32; 4];
        assert_eq!(
            hx_hxnm_score_candidates(
                handle,
                slot,
                cands.as_ptr(),
                cands.len(),
                scores.as_mut_ptr()
            ),
            HX_TYPING_OK
        );
        assert!(scores.iter().any(|&s| s != 0));

        let mut next_slot = 0u32;
        assert_eq!(hx_hxnm_step(handle, slot, 25, &mut next_slot), HX_TYPING_OK);
        assert_eq!(next_slot, 2);

        let mut top_ids = [0u32; 3];
        let mut top_scores = [0i32; 3];
        let mut out_count = 0usize;
        assert_eq!(
            hx_hxnm_next_words(
                handle,
                next_slot,
                3,
                top_ids.as_mut_ptr(),
                top_scores.as_mut_ptr(),
                &mut out_count
            ),
            HX_TYPING_OK
        );
        assert_eq!(out_count, 3);
        assert!(top_ids.iter().all(|&id| id > 0 && id < 20_000));

        let retro_cands = [10u32, 25, 40];
        let mut retro_scores = [0i32; 3];
        assert_eq!(
            hx_hxnm_retro_score(
                handle,
                slot,
                retro_cands.as_ptr(),
                retro_cands.len(),
                99,
                retro_scores.as_mut_ptr()
            ),
            HX_TYPING_OK
        );

        assert_eq!(
            hx_hxnm_score_candidates(core::ptr::null(), 0, cands.as_ptr(), 4, scores.as_mut_ptr()),
            HX_TYPING_ERR_NULL
        );
        assert_eq!(
            hx_hxnm_score_candidates(handle, 99, cands.as_ptr(), 4, scores.as_mut_ptr()),
            HX_TYPING_ERR_INVALID_ARG
        );

        hx_hxnm_close(handle);
        hx_hxnm_close(core::ptr::null_mut());
    }
}

#[test]
fn hxnm_hostile_extreme_scales_and_biases_saturate_deterministically() {
    use hex_typing::hxnm::{
        HXNM_D_EMB, HXNM_D_IN, HXNM_GATE_ROWS, HXNM_H, HXNM_L1_COLS, HXNM_L2_COLS, HXNM_OOV,
        HXNM_VOCAB, PreWordQuery,
    };

    let base_img = build_synthetic_hxnm_v1(0xDEAD_BEEF, "en", false);
    let sec_emb = u32::from_le_bytes(base_img[40..44].try_into().unwrap()) as usize;
    let sec_l1 = u32::from_le_bytes(base_img[44..48].try_into().unwrap()) as usize;
    let sec_l2 = u32::from_le_bytes(base_img[48..52].try_into().unwrap()) as usize;
    let sec_head = u32::from_le_bytes(base_img[52..56].try_into().unwrap()) as usize;

    let word_scales_at = sec_emb + HXNM_VOCAB * HXNM_D_EMB;
    let unigram_bias_at = word_scales_at + HXNM_VOCAB * 4;
    let oov_emb_at = unigram_bias_at + HXNM_VOCAB * 2;
    let oov_scales_at = oov_emb_at + HXNM_OOV * HXNM_D_EMB;
    let up_w_at = oov_scales_at + HXNM_OOV * 4;
    let up_scales_at = up_w_at + HXNM_D_IN * HXNM_D_EMB;
    let up_bias_at = up_scales_at + HXNM_D_IN * 4;

    let l1_scales_at = sec_l1 + HXNM_GATE_ROWS * HXNM_L1_COLS;
    let l1_bias_at = l1_scales_at + HXNM_GATE_ROWS * 4;
    let l2_scales_at = sec_l2 + HXNM_GATE_ROWS * HXNM_L2_COLS;
    let l2_bias_at = l2_scales_at + HXNM_GATE_ROWS * 4;
    let head_scales_at = sec_head + HXNM_D_EMB * HXNM_H;
    let head_bias_at = head_scales_at + HXNM_D_EMB * 4;

    let write_f32_slice = |buf: &mut [u8], at: usize, count: usize, val: f32| {
        let bits = val.to_bits().to_le_bytes();
        for i in 0..count {
            buf[at + 4 * i..at + 4 * (i + 1)].copy_from_slice(&bits);
        }
    };
    let write_i32_slice = |buf: &mut [u8], at: usize, count: usize, val: i32| {
        let le = val.to_le_bytes();
        for i in 0..count {
            buf[at + 4 * i..at + 4 * (i + 1)].copy_from_slice(&le);
        }
    };

    let hostile_scales = [
        f32::MAX,
        -f32::MAX,
        f32::MIN_POSITIVE,
        -f32::MIN_POSITIVE,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
    ];

    for &scale in &hostile_scales {
        for &bias in &[0i32, i32::MAX, i32::MIN] {
            let mut img = base_img.clone();
            write_f32_slice(&mut img, word_scales_at, 64, scale);
            write_f32_slice(&mut img, oov_scales_at, 64, scale);
            write_f32_slice(&mut img, up_scales_at, HXNM_D_IN, scale);
            write_i32_slice(&mut img, up_bias_at, HXNM_D_IN, bias);
            write_f32_slice(&mut img, l1_scales_at, HXNM_GATE_ROWS, scale);
            write_i32_slice(&mut img, l1_bias_at, HXNM_GATE_ROWS, bias);
            write_f32_slice(&mut img, l2_scales_at, HXNM_GATE_ROWS, scale);
            write_i32_slice(&mut img, l2_bias_at, HXNM_GATE_ROWS, bias);
            write_f32_slice(&mut img, head_scales_at, HXNM_D_EMB, scale);
            write_i32_slice(&mut img, head_bias_at, HXNM_D_EMB, bias);

            let neon = Hxnm::open(&img)
                .expect("open hostile hxnm")
                .with_kernel(Kernel::Neon);
            let scalar = Hxnm::open(&img)
                .expect("open hostile hxnm")
                .with_kernel(Kernel::Scalar);

            let mut st_n = HxnmState::zeroed();
            let mut st_s = HxnmState::zeroed();
            neon.init_state(&mut st_n);
            scalar.init_state(&mut st_s);
            assert_eq!(st_n.query, st_s.query);

            for &wid in &[0u32, 1, 2, 15, 20_005] {
                let prev_n = st_n;
                let prev_s = st_s;
                neon.step(&prev_n, wid, &mut st_n);
                scalar.step(&prev_s, wid, &mut st_s);
                assert_eq!(st_n.h1, st_s.h1);
                assert_eq!(st_n.c1, st_s.c1);
                assert_eq!(st_n.h2, st_s.h2);
                assert_eq!(st_n.c2, st_s.c2);
                assert_eq!(st_n.query, st_s.query);
            }

            let prev_n = st_n;
            let prev_s = st_s;
            neon.step_oov_bytes(&prev_n, b"hostilescaleword", &mut st_n);
            scalar.step_oov_bytes(&prev_s, b"hostilescaleword", &mut st_s);
            assert_eq!(st_n.query, st_s.query);

            let extreme_q_pos = PreWordQuery {
                q: [127; HXNM_D_EMB],
                scale_q16: u32::MAX,
            };
            let extreme_q_neg = PreWordQuery {
                q: [-128; HXNM_D_EMB],
                scale_q16: u32::MAX,
            };
            let cands = [1u32, 2, 3, 20_001];
            assert_eq!(
                neon.score_candidates(&extreme_q_pos, &cands),
                scalar.score_candidates(&extreme_q_pos, &cands)
            );
            assert_eq!(
                neon.score_candidates(&extreme_q_neg, &cands),
                scalar.score_candidates(&extreme_q_neg, &cands)
            );

            let mut top_n = [(0u32, 0i32); 4];
            let mut top_s = [(0u32, 0i32); 4];
            assert_eq!(neon.next_word_top_k(&extreme_q_pos, 4, &mut top_n), 4);
            assert_eq!(scalar.next_word_top_k(&extreme_q_pos, 4, &mut top_s), 4);
            assert_eq!(top_n, top_s);

            let (rn, _) = neon.score_retroactive_2word(&st_n, &[1, 2, 20_001], 3);
            let (rs, _) = scalar.score_retroactive_2word(&st_s, &[1, 2, 20_001], 3);
            assert_eq!(rn, rs);
        }
    }

    // Also verify hostile f16 word scales (max finite 0x7BFF, -max 0xFBFF, +Inf 0x7C00, NaN 0x7E00).
    let mut img_f16 = build_synthetic_hxnm_v1(0xCAFE_1234, "en", true);
    let f16_scales_at =
        u32::from_le_bytes(img_f16[40..44].try_into().unwrap()) as usize + HXNM_VOCAB * HXNM_D_EMB;
    for (i, &bits) in [0x7BFFu16, 0xFBFF, 0x7C00, 0xFC00, 0x7E00, 0x0001]
        .iter()
        .enumerate()
    {
        let off = f16_scales_at + 2 * (i + 1);
        img_f16[off..off + 2].copy_from_slice(&bits.to_le_bytes());
    }
    let m16 = Hxnm::open(&img_f16).expect("open f16 hostile hxnm");
    let q_max = PreWordQuery {
        q: [127; HXNM_D_EMB],
        scale_q16: u32::MAX,
    };
    for wid in 1..=6u32 {
        let sc = m16.score_single(&q_max, wid);
        assert!((i32::MIN / 2..=i32::MAX / 2).contains(&sc));
    }
}

#[test]
fn hextm_v3_and_v4_reject_overflowing_and_malformed_headers() {
    use hex_typing::hextm::{HEXTM_MAGIC, HEXTM_V3, HEXTM_V4, HextmError, V4_HEADER_BYTES};

    let make_v3_header = |words: u32, bigrams: u32, blob_len: u32| -> Vec<u8> {
        let mut buf = vec![0u8; 36]; // 28 B header + 1 valid 8 B alphabet entry
        buf[0..4].copy_from_slice(&HEXTM_MAGIC.to_le_bytes());
        buf[4..8].copy_from_slice(&HEXTM_V3.to_le_bytes());
        buf[8..12].copy_from_slice(&words.to_le_bytes());
        buf[12..16].copy_from_slice(&bigrams.to_le_bytes());
        buf[16..20].copy_from_slice(&blob_len.to_le_bytes());
        buf[20..24].copy_from_slice(&1u32.to_le_bytes());
        buf[24..26].copy_from_slice(b"en");
        buf[28..32].copy_from_slice(&u32::from('a').to_le_bytes());
        buf[32] = 1;
        buf[33] = 1;
        buf
    };

    for (words, bigrams, blob_len) in [
        (u32::MAX, 0, 0),
        (0x4000_0000, 0, 0),
        (1, u32::MAX, 0),
        (1, 0x4000_0000, 0),
        (1, 1, u32::MAX),
        (u32::MAX, u32::MAX, u32::MAX),
    ] {
        let hdr = make_v3_header(words, bigrams, blob_len);
        assert_eq!(HextmV3::open(&hdr).err(), Some(HextmError::SizeMismatch));
        assert_eq!(Hextm::open(&hdr).err(), Some(HextmError::SizeMismatch));
    }

    let make_v4_header = |words: u32, bigrams: u32, trigrams: u32, joins: u32, lex_blob: u32| {
        let mut buf = vec![0u8; V4_HEADER_BYTES + 8]; // 64 B header + 1 valid 8 B alphabet entry
        buf[0..4].copy_from_slice(&HEXTM_MAGIC.to_le_bytes());
        buf[4..8].copy_from_slice(&HEXTM_V4.to_le_bytes());
        buf[8..12].copy_from_slice(&words.to_le_bytes());
        buf[12..16].copy_from_slice(&bigrams.to_le_bytes());
        buf[16..20].copy_from_slice(&trigrams.to_le_bytes());
        buf[20..24].copy_from_slice(&joins.to_le_bytes());
        buf[24..28].copy_from_slice(&lex_blob.to_le_bytes());
        buf[28..32].copy_from_slice(&0u32.to_le_bytes());
        buf[32..36].copy_from_slice(&words.min(4).to_le_bytes());
        buf[36..40].copy_from_slice(&words.min(4).to_le_bytes());
        buf[40..44].copy_from_slice(&1u32.to_le_bytes());
        buf[44..46].copy_from_slice(b"en");
        buf[64..68].copy_from_slice(&u32::from('a').to_le_bytes());
        buf[68] = 1;
        buf[69] = 1;
        buf
    };

    for (words, bigrams, trigrams, joins, lex_blob) in [
        (0, 0, 0, 0, 0),
        (u32::MAX, 0, 0, 0, 0),
        (0x0100_0000, 0, 0, 0, 0),
        (4, 0x0100_0000, 0, 0, 0),
        (4, 0, u32::MAX, 0, 0),
        (4, 0, 0x2492_4925, 0, 0), // 7 * 0x2492_4925 wraps mod 2^32
        (4, 0, 0, u32::MAX, 0),
        (4, 0, 0, 0x1111_1112, 0), // 15 * 0x1111_1112 wraps mod 2^32
        (4, 0, 0, 0, u32::MAX),
        (0x00FF_FFFF, 0x00FF_FFFF, u32::MAX, u32::MAX, u32::MAX),
    ] {
        let hdr = make_v4_header(words, bigrams, trigrams, joins, lex_blob);
        assert!(HextmV4::open(&hdr).is_err());
        assert!(Hextm::open(&hdr).is_err());
    }
}

#[test]
fn ffi_rejects_null_zero_and_oversized_lengths() {
    let bytes = build_synthetic_hxnm_v1(13, "en", false);
    unsafe {
        assert!(hx_hxnm_open_bytes(core::ptr::null(), 0).is_null());
        assert!(hx_hxnm_open_bytes(core::ptr::null(), bytes.len()).is_null());
        assert!(hx_hxnm_open_bytes(bytes.as_ptr(), 0).is_null());
        assert!(hx_hxnm_open_bytes(bytes.as_ptr(), (isize::MAX as usize) + 1).is_null());
        assert!(hx_hxnm_open_bytes(bytes.as_ptr(), usize::MAX).is_null());

        let handle = hx_hxnm_open_bytes(bytes.as_ptr(), bytes.len());
        assert!(!handle.is_null());

        let cands = [1u32, 2, 3, 4];
        let mut scores = [0i32; 4];
        let mut word_ids = [0u32; 4];
        let mut out_count = 0usize;

        for bad_len in [0usize, (isize::MAX as usize) + 1, usize::MAX] {
            assert_eq!(
                hx_hxnm_score_candidates(handle, 0, cands.as_ptr(), bad_len, scores.as_mut_ptr()),
                HX_TYPING_ERR_INVALID_ARG
            );
            assert_eq!(
                hx_hxnm_next_words(
                    handle,
                    0,
                    bad_len,
                    word_ids.as_mut_ptr(),
                    scores.as_mut_ptr(),
                    &mut out_count
                ),
                HX_TYPING_ERR_INVALID_ARG
            );
            assert_eq!(
                hx_hxnm_retro_score(handle, 0, cands.as_ptr(), bad_len, 1, scores.as_mut_ptr()),
                HX_TYPING_ERR_INVALID_ARG
            );
        }

        hx_hxnm_close(handle);
    }
}

#[test]
#[should_panic]
fn dot32_i8_panics_on_short_slice_neon() {
    let a = [1i8; 32];
    let short_b = [2u8; 31];
    let _ = hex_typing::hxnm::kernel::dot32_i8(&a, &short_b, Kernel::Neon);
}

#[test]
#[should_panic]
fn dot32_i8_panics_on_short_slice_scalar() {
    let a = [1i8; 32];
    let short_b = [2u8; 31];
    let _ = hex_typing::hxnm::kernel::dot32_i8(&a, &short_b, Kernel::Scalar);
}

#[test]
#[should_panic]
fn dot_rows4_32_panics_on_short_slice_neon() {
    let q = [1i8; 32];
    let short_rows = [2u8; 127];
    let _ = hex_typing::hxnm::kernel::dot_rows4_32(&q, &short_rows, Kernel::Neon);
}

#[test]
#[should_panic]
fn dot_rows4_32_panics_on_short_slice_scalar() {
    let q = [1i8; 32];
    let short_rows = [2u8; 127];
    let _ = hex_typing::hxnm::kernel::dot_rows4_32(&q, &short_rows, Kernel::Scalar);
}

#[test]
#[should_panic]
fn gemv_i8_panics_on_short_weights_neon() {
    let weights = [1u8; 127]; // 4 * 32 - 1
    let x = [1i8; 32];
    let mut out = [0i32; 4];
    hex_typing::hxnm::kernel::gemv_i8(&weights, 32, &x, &mut out, Kernel::Neon);
}

#[test]
#[should_panic]
fn gemv_i8_panics_on_short_x_neon() {
    let weights = [1u8; 128];
    let x = [1i8; 31];
    let mut out = [0i32; 4];
    hex_typing::hxnm::kernel::gemv_i8(&weights, 32, &x, &mut out, Kernel::Neon);
}

#[test]
#[should_panic]
fn gemv_i8_panics_on_unaligned_cols_neon() {
    let weights = [1u8; 48];
    let x = [1i8; 48];
    let mut out = [0i32; 1];
    hex_typing::hxnm::kernel::gemv_i8(&weights, 48, &x, &mut out, Kernel::Neon);
}
