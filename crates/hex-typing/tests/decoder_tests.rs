use hex_typing::decoder::{
    BeamScratch, DecodeReplacement, DecoderPolicy, HxnmInterpolator, KeyLayout, LanguageModel,
    Sidecars, TapPoint, WordDecodeContext, decide_word, decode_sentence, next_word_suggestions,
    predict_next_words_for_prefix,
};
use hex_typing::ffi::{
    HX_POLICY_H1, HX_POLICY_LEGACY, HX_TYPING_ERR_INVALID_ARG, HX_TYPING_ERR_INVALID_MODEL,
    HX_TYPING_ERR_NULL, HX_TYPING_OK, hx_hextm_attach_hxkg_bytes, hx_hextm_attach_hxnm_bytes,
    hx_hextm_close, hx_hextm_decode_word, hx_hextm_next_words, hx_hextm_open_bytes,
    hx_hextm_set_policy, hx_hextm_version, hx_hextm_word_bytes, hx_hextm_word_count,
};
use hex_typing::hextm::{HextmV3, HextmV4, HextmV4Builder, SENTENCE_START_TOKEN};
use hex_typing::hxkg::Hxkg;
use hex_typing::hxnm::{Hxnm, HxnmState, build_synthetic_hxnm_v1};
use hex_typing::mmap::ReadOnlyMmap;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

#[test]
fn hextm_v3_real_english_repairs_splits_h1_policy_and_trap_protection() {
    let model_path = repo_root().join("ios/HEXKeyboard/TypingModel/en.hextm");
    let hxkg_path = repo_root().join("ios/HEXKeyboard/TypingModel/en.hxkg");
    let mapped = ReadOnlyMmap::open(&model_path).expect("mmap en.hextm");
    let kg_mapped = ReadOnlyMmap::open(&hxkg_path).expect("mmap en.hxkg");
    let v3 = HextmV3::open(&mapped).expect("open en.hextm v3");
    let kg = Hxkg::open(&kg_mapped).expect("open en.hxkg v1");

    let layout = KeyLayout::for_language("en");
    let sidecars = Sidecars::discover_for_model(&v3, &model_path, None);
    let h1 = DecoderPolicy::h1().tuned_for_language("en");
    let legacy = DecoderPolicy::legacy().tuned_for_language("en");
    let mut scratch = BeamScratch::new();

    // 1. Classic transposition: `teh -> the`
    let dec_teh = decode_sentence(
        &v3,
        &layout,
        Some(&kg),
        None,
        &h1,
        &sidecars,
        &mut scratch,
        "teh quick fox jumped",
        None,
    );
    assert_eq!(dec_teh, "the quick fox jumped");

    // 2. Contested real-word transposition: `form -> from` unlocked by H1 policy, kept by Legacy,
    //    and preserved when `form` is literally intended!
    let s_form_h1 = decode_sentence(
        &v3,
        &layout,
        Some(&kg),
        None,
        &h1,
        &sidecars,
        &mut scratch,
        "working form home today",
        None,
    );
    assert_eq!(s_form_h1, "working from home today");

    let s_form_legacy = decode_sentence(
        &v3,
        &layout,
        Some(&kg),
        None,
        &legacy,
        &sidecars,
        &mut scratch,
        "working form home today",
        None,
    );
    assert_eq!(s_form_legacy, "working form home today");

    for form_trap in [
        "please sign the medical consent form at reception",
        "submit the reimbursement form before Friday",
    ] {
        let got = decode_sentence(
            &v3,
            &layout,
            Some(&kg),
            None,
            &h1,
            &sidecars,
            &mut scratch,
            form_trap,
            None,
        );
        assert_eq!(got, form_trap);
    }

    // 3. Missed-space 2-word split: `inthe -> in the`, `alot -> a lot`, `dontknow -> don't know`, `iwant -> I want`
    let s_split = decode_sentence(
        &v3,
        &layout,
        Some(&kg),
        None,
        &h1,
        &sidecars,
        &mut scratch,
        "left my keys inthe bowl thanks alot honestly iwant ramen",
        None,
    );
    assert_eq!(
        s_split,
        "left my keys in the bowl thanks a lot honestly I want ramen"
    );

    let s_dontknow = decode_sentence(
        &v3,
        &layout,
        Some(&kg),
        None,
        &h1,
        &sidecars,
        &mut scratch,
        "honestly I dontknow why",
        None,
    );
    assert_eq!(s_dontknow, "honestly I don't know why");

    // 4. Proper-noun mid-word Shift split (`laterMary -> later Mary`) under H1, while camelCase stays untouched!
    let s_mary_h1 = decode_sentence(
        &v3,
        &layout,
        Some(&kg),
        None,
        &h1,
        &sidecars,
        &mut scratch,
        "see you laterMary at noon",
        None,
    );
    assert_eq!(s_mary_h1, "see you later Mary at noon");

    let s_mary_legacy = decode_sentence(
        &v3,
        &layout,
        Some(&kg),
        None,
        &legacy,
        &sidecars,
        &mut scratch,
        "see you laterMary at noon",
        None,
    );
    assert_eq!(s_mary_legacy, "see you laterMary at noon");

    // 5. Structural protection: `kubectl`, URLs, paths, emails, `@handles`, `#tags`, `snake_case`, `camelCase`, `ALL_CAPS`, digits
    for trap_sentence in [
        "run kubectl describe pod on the staging namespace",
        "check https://anoma.ly/hex and /etc/resolv.conf today",
        "email support@example.com or ping @maintainer #release",
        "measure physFootprint and validMargin with beam_width",
        "emit canonical sorted JSON and SHA256 over HTTPS",
        "pass sixteen kilobyte page alignment flags to cmake",
        "walk down to grab afternoon matcha",
    ] {
        let got = decode_sentence(
            &v3,
            &layout,
            Some(&kg),
            None,
            &h1,
            &sidecars,
            &mut scratch,
            trap_sentence,
            None,
        );
        assert_eq!(
            got, trap_sentence,
            "corrupted trap sentence: {trap_sentence}"
        );
    }

    // 6. Noisy 2D spatial tap coordinates with `Hxkg` mixture: shifted tap near 'h'/'g' border in "tge" -> "the"
    let c_t = layout.center_of('t').unwrap();
    let c_g = layout.center_of('g').unwrap();
    let c_h = layout.center_of('h').unwrap();
    let c_e = layout.center_of('e').unwrap();
    let border_gh = TapPoint::new(0.55 * c_g.x + 0.45 * c_h.x, 0.5 * (c_g.y + c_h.y));
    let dec_noisy = decide_word(
        &v3,
        &layout,
        Some(&kg),
        &h1,
        &mut scratch,
        "tge",
        Some(&[c_t, border_gh, c_e]),
        &WordDecodeContext::default(),
        &|_| true,
    );
    let id_the = v3.lookup_word("the").unwrap();
    assert_eq!(dec_noisy.replacement, DecodeReplacement::Word(id_the));
    assert!(dec_noisy.reading_count >= 1);
    assert_eq!(dec_noisy.readings[0].word_id, id_the);
}

#[test]
fn hextm_v4_trigrams_mkn_join_table_and_hxnm_lambda_interpolation() {
    let mut b = HextmV4Builder::new("en", "abcdefghijklmnopqrstuvwxyz'");
    let unigrams = [
        ("the", 8000),
        ("we're", 2200),
        ("were", 2400),
        ("boarding", 600),
        ("soaked", 400),
        ("chairs", 500),
        ("heads", 550),
        ("up", 3000),
        ("when", 3200),
        ("it's", 2600),
        ("its", 2500),
        ("ready", 900),
        ("tail", 350),
        ("chased", 300),
        ("in", 5000),
        ("of", 5200),
        ("course", 800),
        ("don't", 1800),
        ("know", 1900),
        ("merge", 450),
        ("to", 6000),
    ];
    let bigrams = [
        (SENTENCE_START_TOKEN, "heads", 200),
        (SENTENCE_START_TOKEN, "chairs", 180),
        ("heads", "up", 190),
        ("up", "we're", 140),
        ("we're", "boarding", 180),
        ("chairs", "were", 170),
        ("were", "soaked", 150),
        ("when", "it's", 210),
        ("it's", "ready", 195),
        ("ready", "to", 180),
        ("to", "merge", 160),
        ("chased", "its", 140),
        ("its", "tail", 130),
        ("in", "the", 900),
        ("of", "course", 420),
        ("don't", "know", 480),
    ];
    b.fit_mkn_from_counts(&unigrams, &bigrams);

    // Trigrams sharpening `we're`/`were` and `it's`/`its` and `ready to merge`
    b.add_trigram_q3("heads", "up", "we're", 8);
    b.add_trigram_q3("up", "we're", "boarding", 8);
    b.add_trigram_q3("chairs", "were", "soaked", 9);
    b.add_trigram_q3("when", "it's", "ready", 8);
    b.add_trigram_q3("it's", "ready", "to", 8);
    b.add_trigram_q3("ready", "to", "merge", 7);

    // Empirical missed-space join table
    b.add_missed_space_join_q3("in", "the", 12);
    b.add_missed_space_join_q3("of", "course", 16);
    b.add_missed_space_join_q3("don't", "know", 14);

    let v4_bytes = b.build().expect("build v4");
    let v4 = HextmV4::open(&v4_bytes).expect("open v4");
    let layout = KeyLayout::qwerty_english();
    let policy = DecoderPolicy::h1().tuned_for_language("en");
    let sidecars = Sidecars::default();
    let mut scratch = BeamScratch::new();

    // Verify trigram + MKN conversational repairs on HextmV4!
    let s1 = decode_sentence(
        &v4,
        &layout,
        None,
        None,
        &policy,
        &sidecars,
        &mut scratch,
        "heads up were boarding",
        None,
    );
    assert_eq!(s1, "heads up we're boarding");

    let s1_trap = decode_sentence(
        &v4,
        &layout,
        None,
        None,
        &policy,
        &sidecars,
        &mut scratch,
        "chairs were soaked",
        None,
    );
    assert_eq!(s1_trap, "chairs were soaked");

    let s2 = decode_sentence(
        &v4,
        &layout,
        None,
        None,
        &policy,
        &sidecars,
        &mut scratch,
        "when its ready to merge",
        None,
    );
    assert_eq!(s2, "when it's ready to merge");

    let s2_trap = decode_sentence(
        &v4,
        &layout,
        None,
        None,
        &policy,
        &sidecars,
        &mut scratch,
        "chased its tail",
        None,
    );
    assert_eq!(s2_trap, "chased its tail");

    // Verify empirical missed-space join table in HextmV4!
    let s_join = decode_sentence(
        &v4,
        &layout,
        None,
        None,
        &policy,
        &sidecars,
        &mut scratch,
        "ofcourse inthe dontknow",
        None,
    );
    assert_eq!(s_join, "of course in the don't know");

    // Verify trigram-backed next-word prediction ("ready to" -> "merge" ranked #1!)
    let nw = predict_next_words_for_prefix(&v4, None, &policy, &sidecars, "ready to", 3);
    assert_eq!(nw.first().map(String::as_str), Some("merge"));

    // Verify Hxnm v1 log-linear interpolation seam (`lambda = 0.0`, `0.4`, `1.0`, custom `hxnm_weight`)!
    let hxnm_bytes = build_synthetic_hxnm_v1(0x1234_5678, "en", false);
    let hxnm = Hxnm::open(&hxnm_bytes).expect("open synthetic hxnm");
    let mut st = HxnmState::zeroed();
    hxnm.init_state(&mut st);

    let id_ready = v4.lookup_word("ready").unwrap();
    let id_to = v4.lookup_word("to").unwrap();
    let id_merge = v4.lookup_word("merge").unwrap();

    let classical = v4
        .classical_cost(Some(id_ready), Some(id_to), id_merge)
        .unwrap();
    let interp0 = HxnmInterpolator::new(&hxnm, 0.0);
    assert_eq!(
        interp0.lm_cost(&v4, Some(id_ready), Some(id_to), Some(&st.query), id_merge),
        Some(classical)
    );

    let interp1 = HxnmInterpolator::new(&hxnm, 1.0);
    let pure_nn = interp1.hxnm_cost(&st.query, id_merge);
    assert!(
        (interp1
            .lm_cost(&v4, Some(id_ready), Some(id_to), Some(&st.query), id_merge)
            .unwrap()
            - pure_nn)
            .abs()
            < 1e-6
    );

    let interp_mid = HxnmInterpolator::new(&hxnm, 0.4).with_hxnm_weight(1.25);
    let expected_mid = 0.6 * classical + 0.4 * (pure_nn * 1.25);
    let got_mid = interp_mid
        .lm_cost(&v4, Some(id_ready), Some(id_to), Some(&st.query), id_merge)
        .unwrap();
    assert!((got_mid - expected_mid).abs() < 1e-5);

    let mut sug_ids = [0u32; 4];
    let n_sug = next_word_suggestions(
        &v4,
        Some(id_ready),
        Some(id_to),
        Some((&interp_mid, &st.query)),
        4,
        &mut sug_ids,
    );
    assert_eq!(n_sug, 4);

    let s_with_nn = decode_sentence(
        &v4,
        &layout,
        None,
        Some(&interp_mid),
        &policy,
        &sidecars,
        &mut scratch,
        "when its ready to merge",
        None,
    );
    assert!(!s_with_nn.is_empty());
}

#[test]
fn ffi_hextm_decoder_v3_v4_and_hostile_guards() {
    let v3_path = repo_root().join("ios/HEXKeyboard/TypingModel/en.hextm");
    let kg_path = repo_root().join("ios/HEXKeyboard/TypingModel/en.hxkg");
    let v3_mmap = ReadOnlyMmap::open(&v3_path).unwrap();
    let kg_mmap = ReadOnlyMmap::open(&kg_path).unwrap();
    let hxnm_bytes = build_synthetic_hxnm_v1(99, "en", false);

    unsafe {
        assert!(hx_hextm_open_bytes(core::ptr::null(), 100).is_null());
        assert!(hx_hextm_open_bytes(v3_mmap.as_ptr(), 0).is_null());
        assert!(hx_hextm_open_bytes(v3_mmap.as_ptr(), (isize::MAX as usize) + 1).is_null());
        assert_eq!(hx_hextm_version(core::ptr::null()), 0);
        assert_eq!(hx_hextm_word_count(core::ptr::null()), 0);

        let h = hx_hextm_open_bytes(v3_mmap.as_ptr(), v3_mmap.len());
        assert!(!h.is_null());
        assert_eq!(hx_hextm_version(h), 3);
        assert_eq!(hx_hextm_word_count(h), 100_357);

        assert_eq!(hx_hextm_set_policy(h, HX_POLICY_LEGACY), HX_TYPING_OK);
        assert_eq!(hx_hextm_set_policy(h, HX_POLICY_H1), HX_TYPING_OK);
        assert_eq!(hx_hextm_set_policy(h, 99), HX_TYPING_ERR_INVALID_ARG);

        assert_eq!(
            hx_hextm_attach_hxkg_bytes(h, kg_mmap.as_ptr(), kg_mmap.len()),
            HX_TYPING_OK
        );
        assert_eq!(
            hx_hextm_attach_hxkg_bytes(h, v3_mmap.as_ptr(), 64),
            HX_TYPING_ERR_INVALID_MODEL
        );
        assert_eq!(
            hx_hextm_attach_hxnm_bytes(h, hxnm_bytes.as_ptr(), hxnm_bytes.len(), 0.25),
            HX_TYPING_OK
        );
        assert_eq!(
            hx_hextm_attach_hxnm_bytes(h, hxnm_bytes.as_ptr(), hxnm_bytes.len(), 1.5),
            HX_TYPING_ERR_INVALID_ARG
        );
        assert_eq!(
            hx_hextm_attach_hxnm_bytes(h, core::ptr::null(), 0, 0.0),
            HX_TYPING_OK
        );

        // Decode `teh -> the` and `laterMary -> later Mary` via C ABI
        let mut out_buf = [0u8; 64];
        let mut out_len = 0usize;
        let mut replaced = 0i32;
        assert_eq!(
            hx_hextm_decode_word(
                h,
                b"teh".as_ptr(),
                3,
                core::ptr::null(),
                0,
                -1,
                -1,
                0,
                out_buf.as_mut_ptr(),
                out_buf.len(),
                &mut out_len,
                &mut replaced,
            ),
            HX_TYPING_OK
        );
        assert_eq!(replaced, 1);
        assert_eq!(&out_buf[..out_len], b"the");

        assert_eq!(
            hx_hextm_decode_word(
                h,
                b"laterMary".as_ptr(),
                9,
                core::ptr::null(),
                0,
                -1,
                -1,
                0,
                out_buf.as_mut_ptr(),
                out_buf.len(),
                &mut out_len,
                &mut replaced,
            ),
            HX_TYPING_OK
        );
        assert_eq!(replaced, 1);
        assert_eq!(&out_buf[..out_len], b"later Mary");

        // Reject invalid UTF-8, NaN tap_xy, misaligned pointers, and oversized lengths
        let bad_utf8 = [0xFFu8, 0xFE];
        assert_eq!(
            hx_hextm_decode_word(
                h,
                bad_utf8.as_ptr(),
                bad_utf8.len(),
                core::ptr::null(),
                0,
                -1,
                -1,
                0,
                out_buf.as_mut_ptr(),
                out_buf.len(),
                &mut out_len,
                &mut replaced,
            ),
            HX_TYPING_ERR_INVALID_ARG
        );

        let nan_xy = [f32::NAN, 10.0, 20.0, 30.0];
        assert_eq!(
            hx_hextm_decode_word(
                h,
                b"to".as_ptr(),
                2,
                nan_xy.as_ptr(),
                2,
                -1,
                -1,
                0,
                out_buf.as_mut_ptr(),
                out_buf.len(),
                &mut out_len,
                &mut replaced,
            ),
            HX_TYPING_ERR_INVALID_ARG
        );

        let unaligned_f32_bytes = [0u8; 16];
        let unaligned_ptr = unaligned_f32_bytes.as_ptr().add(1).cast::<f32>();
        assert_eq!(
            hx_hextm_decode_word(
                h,
                b"to".as_ptr(),
                2,
                unaligned_ptr,
                1,
                -1,
                -1,
                0,
                out_buf.as_mut_ptr(),
                out_buf.len(),
                &mut out_len,
                &mut replaced,
            ),
            HX_TYPING_ERR_INVALID_ARG
        );

        let mut next_ids = [0u32; 3];
        let mut next_n = 0usize;
        assert_eq!(
            hx_hextm_next_words(h, -1, 100, 3, next_ids.as_mut_ptr(), &mut next_n),
            HX_TYPING_OK
        );
        for &wid in &next_ids[..next_n] {
            let mut wlen = 0usize;
            assert_eq!(
                hx_hextm_word_bytes(h, wid, out_buf.as_mut_ptr(), out_buf.len(), &mut wlen),
                HX_TYPING_OK
            );
            assert!(wlen > 0);
        }

        assert_eq!(
            hx_hextm_next_words(
                core::ptr::null(),
                -1,
                1,
                3,
                next_ids.as_mut_ptr(),
                &mut next_n
            ),
            HX_TYPING_ERR_NULL
        );

        hx_hextm_close(h);
        hx_hextm_close(core::ptr::null_mut());
    }
}

#[test]
fn hostile_empty_unicode_and_oversized_inputs_never_panic() {
    let v3_path = repo_root().join("ios/HEXKeyboard/TypingModel/en.hextm");
    let mapped = ReadOnlyMmap::open(&v3_path).unwrap();
    let v3 = HextmV3::open(&mapped).unwrap();
    let layout = KeyLayout::qwerty_english();
    let policy = DecoderPolicy::h1();
    let sidecars = Sidecars::default();
    let mut scratch = BeamScratch::new();

    let long_alpha: String = "a".repeat(256);
    let long_sentence: String = (0..100).map(|_| "teh ").collect();
    let hostile_inputs = [
        "",
        " ",
        "\t\r\n",
        "🚀🔥🎉",
        "مرحبا بالعالم",
        "日本語のテキスト",
        "e\u{0301}cole",
        "''''''",
        "a",
        &long_alpha,
        &long_sentence,
        "http://[::1]:8080/path?x=1&y=2#frag",
    ];

    for inp in hostile_inputs {
        let _ = decode_sentence(
            &v3,
            &layout,
            None,
            None,
            &policy,
            &sidecars,
            &mut scratch,
            inp,
            None,
        );
        let _ = predict_next_words_for_prefix(&v3, None, &policy, &sidecars, inp, 3);
    }

    // Degenerate zero/NaN layout pitches and NaN/Inf tap coordinates return clean empty decisions.
    let mut zero_layout = layout;
    zero_layout.pitch_x = 0.0;
    let dec = decide_word(
        &v3,
        &zero_layout,
        None,
        &policy,
        &mut scratch,
        "teh",
        Some(&[
            TapPoint::new(f32::NAN, f32::INFINITY),
            TapPoint::new(f32::NEG_INFINITY, 0.0),
            TapPoint::new(0.0, 0.0),
        ]),
        &WordDecodeContext::default(),
        &|_| true,
    );
    assert_eq!(dec.replacement, DecodeReplacement::None);
}

#[test]
fn crate_sources_contain_zero_private_paths_or_internal_codenames() {
    fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() && p.file_name().and_then(|s| s.to_str()) != Some("target") {
                    collect_files(&p, out);
                } else if p
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|e| matches!(e, "rs" | "h" | "toml"))
                {
                    out.push(p);
                }
            }
        }
    }

    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let self_path = crate_dir.join("tests/decoder_tests.rs");
    let mut files = Vec::new();
    collect_files(&crate_dir, &mut files);
    assert!(files.len() >= 15);

    let forbidden = [
        concat!("/", "Users", "/"),
        concat!("/", "home", "/"),
        concat!("/", "var", "/folders/"),
        concat!(".ts", ".net"),
        concat!("cru", "cible"),
        concat!("kit", "box"),
    ];

    for file in files {
        if file == self_path {
            continue;
        }
        let text = std::fs::read_to_string(&file).expect("read source file");
        let low = text.to_lowercase();
        for pat in forbidden {
            assert!(
                !low.contains(&pat.to_lowercase()),
                "forbidden pattern {:?} found in {}",
                pat,
                file.display()
            );
        }
    }
}
