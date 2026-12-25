//! Pointer-driven, full-window proof. Real temporary History file and capture
//! index, two readable manifests; no desktop, microphone or pasteboard.
use super::*;
#[cfg(target_os = "macos")]
use crate::history::{HistoryDraft, HistoryStore};
use crate::rune_ui::{self as window, offscreen};
use rune::{Env, Runtime, text::TextSystem};
use std::fs;

fn settle(rt: &mut Runtime<Ui>) {
    rt.invalidate();
    for _ in 0..15 {
        rt.frame(1. / 60.);
    }
    rt.settle_all();
    rt.frame(0.);
}
fn press(rt: &mut Runtime<Ui>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}
fn open_runtime(ui: Ui) -> Runtime<Ui> {
    let mut rt = offscreen::runtime(
        ui,
        window::view,
        (980., 760.),
        Env {
            scale: 1.,
            system_dark: true,
        },
        TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    settle(&mut rt);
    rt
}
fn assert_tab(rt: &Runtime<Ui>, key: &str, name: &str, count: usize) {
    let elements = rt.elements();
    let el = elements
        .iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing tab {key}"));
    let expected = format!("{name} ({count})");
    assert_eq!(el.role, "tab", "{key}");
    assert_eq!(el.label.as_deref(), Some(expected.as_str()), "{key}");
    let suffix = format!("/{key}/count");
    let count_text = elements
        .iter()
        .find(|e| e.path.ends_with(&suffix))
        .and_then(|e| e.text.as_deref());
    assert_eq!(count_text, Some(count.to_string().as_str()), "{key} count");
}
#[cfg(target_os = "macos")]
fn frames() -> impl FnMut(&mut Runtime<Ui>, &str) {
    let target = std::env::var_os("HEX_UNIFIED_HISTORY_RENDER_DIR").map(|dir| {
        fs::create_dir_all(&dir).unwrap();
        let gpu = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None).unwrap();
        let renderer = offscreen::renderer(&gpu.device);
        let target = offscreen::target(&gpu.device, 980, 760);
        (PathBuf::from(dir), gpu, renderer, target)
    });
    let mut target = target;
    move |rt, name| {
        if let Some((dir, gpu, renderer, target)) = &mut target {
            let rgba = offscreen::paint(gpu, renderer, target, rt);
            rune::render::write_png(&dir.join(format!("{name}.png")), 980, 760, &rgba).unwrap();
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn one_history_filters_and_searches_the_real_owners_without_enlarging_paste_last() {
    walkthrough(false)
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires isolated synthesized WAV, installed Silero and local GGUF; see tests/fixtures/paste-picker/one-history.sh"]
fn actual_cancel_to_mixed_history() {
    walkthrough(true)
}

#[cfg(target_os = "macos")]
fn walkthrough(recover: bool) {
    let mut frame = frames();
    let root = std::env::temp_dir().join(format!("hex-one-history-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let now = crate::history::now_ms();
    let mut store = HistoryStore::open(root.join("history.json"), HistoryRetention::Day, now);
    for i in 0..11 {
        let words = if i == 0 {
            "Find this older dictation"
        } else if i == 10 {
            "Move the review to Friday."
        } else {
            "Design review notes"
        };
        store
            .record(
                HistoryDraft {
                    kind: HistoryKind::Dictation,
                    raw_text: words.into(),
                    final_text: words.into(),
                    ocr_prompt: None,
                    application: None,
                    processing: None,
                    audio_ms: 1200,
                    inference_ms: 90,
                    total_ms: 180,
                    recording: None,
                    model: None,
                },
                now - 4000 - (10 - i) * 65_000,
            )
            .unwrap();
    }
    let h = History::new(store);
    #[cfg(not(target_os = "macos"))]
    let _ = recover;
    #[cfg(target_os = "macos")]
    if recover {
        use crate::transcription::{Transcriber, WarmTranscriber, engine::TranscriptionEngine};
        let path = PathBuf::from(std::env::var_os("HEX_PROOF_MODEL").unwrap());
        let model = crate::parakeet::Parakeet::load_for_benchmark(&path).unwrap();
        let engine = TranscriptionEngine::start(WarmTranscriber::serving(Transcriber::Gguf(
            Box::new(model),
        )))
        .unwrap();
        let mut wav = hound::WavReader::open(std::env::var_os("HEX_PROOF_WAV").unwrap()).unwrap();
        assert_eq!((wav.spec().sample_rate, wav.spec().channels), (48000, 1));
        let pcm = wav
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / 32768.)
            .collect::<Vec<_>>();
        let writer = crate::recognition::cancelled_words::Writer::start(
            h.clone(),
            std::sync::Arc::new(engine),
        )
        .unwrap();
        crate::dictation::audio::tests::cancel_fixture(&pcm, writer);
        let e = h
            .search("purple")
            .pop()
            .expect("heard the synthetic words before Escape");
        assert!(
            e.cancelled && !e.has_recording() && e.processing.is_none() && e.application.is_none()
        );
        assert!(e.final_text.to_lowercase().contains("notebook"));
        assert!(
            e.audio_ms.abs_diff(pcm.len() as u64 / 48) <= 1,
            "no audio after the cancel or before the press"
        );
        println!(
            "Recovered through physical-cancel decision: {} ({} ms, {} retained audio bytes)",
            e.final_text, e.audio_ms, e.recording_bytes
        );
    }
    for (i, words) in ["The label overlaps the chart.", "Legacy annotation"]
        .into_iter()
        .enumerate()
    {
        let at = now - 180_000 - i as u64;
        let ext = if i == 0 { "hexannotation" } else { "scrawl" };
        let b = root.join(format!("{at}.{ext}"));
        fs::create_dir(&b).unwrap();
        let m: scrawl_capture::model::ScrawlBundle = serde_json::from_value(serde_json::json!({"version":1,"id":at.to_string(),"createdAtMs":at,"durationMs":3200,"target":{"mode":"display","displayId":1,"frame":{"x":0,"y":0,"width":64,"height":48,"scale":1}},"transcript":{"source":"hex","text":words,"segments":[],"words":[]},"keyframes":[],"strokes":[],"marks":[],"events":[],"contactSheet":"contact-sheet.png"})).unwrap();
        scrawl_capture::bundle::publish(&b, &m).unwrap();
        if i == 0 {
            crate::capture_host::paste_source::mark_ready(&b, now - 1000).unwrap();
            // A copied package with the same manifest id and receipt must neither duplicate the row nor promote the copy.
            let copy = root.join(format!("{at}-copy.hexannotation"));
            fs::create_dir(&copy).unwrap();
            fs::copy(b.join("annotation.json"), copy.join("annotation.json")).unwrap();
            fs::copy(b.join(".hex-annotate-v1"), copy.join(".hex-annotate-v1")).unwrap();
        }
    }
    let mut index = saved::CaptureStore::open(root.join("index"));
    for (i, (kind, file, words)) in [
        (saved::CaptureKind::Shot, "Chart layout.png", ""),
        (
            saved::CaptureKind::Recording,
            "Review.mov",
            "Scroll through the draft.",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let file = root.join(file);
        fs::write(&file, []).unwrap();
        index
            .record(
                saved::CaptureDraft {
                    kind,
                    file,
                    size: [1280, 800],
                    duration_ms: i as u64 * 12000,
                    words: words.into(),
                    timed: vec![],
                    thumbnail_png: vec![],
                },
                now - 2000 - i as u64 * 11000,
            )
            .unwrap();
    }
    let sources = Sources {
        roots: vec![root.clone()],
        days: Some(7),
        library: true,
        recordings: false,
        annotate: true,
    };
    let (entries, receipts) = capture_rows_from(&sources, now, index.list("", now));
    assert_eq!(
        entries.len(),
        4,
        "one row per owner, no duplicate annotation row"
    );
    let mut ui = window::scenes::mac_fixture();
    ui.settings.capture.enabled = true;
    ui.settings.labs.capture = true;
    ui.pane = Destination::History;
    ui.history = HistoryPane::shared(Some(h.clone()));
    ui.history.unified.enabled = true;
    ui.history.unified.receipts = receipts;
    ui.history.reload(false);
    ui.captures = captures::CapturesPane::fixture_empty();
    ui.captures.entries = entries;
    #[cfg(target_os = "macos")]
    {
        let scope = Scope::new(&root, Some(7));
        let picker = crate::paste::recent::snapshot(&h, Some(&scope), 8, now);
        assert_eq!(picker.len(), 8);
        assert_eq!(
            picker.iter().find(|r| !r.cancelled).unwrap().preview,
            "The label overlaps the chart."
        );
        assert!(!picker.iter().any(
            |row| row.preview == "Legacy annotation" || row.preview.contains("Scroll through")
        ));
    }
    let mut rt = open_runtime(ui);
    let dictations = 11 + usize::from(recover);
    let total = dictations + 4;
    assert!(rt.find("nav-history").is_some());
    assert!(rt.find("nav-capture").is_none());
    assert!(rt.find("nav-annotate").is_none());
    assert!(rt.find("history-type-trigger").is_none());
    assert!(rt.find("history-filter-rail").is_some());
    assert_eq!(
        rows(&rt.state)[usize::from(recover)].kind(),
        Filter::Annotations
    );
    assert_tab(&rt, "history-tab-all", "All", total);
    assert_tab(&rt, "history-tab-dictations", "Dictations", dictations);
    assert_tab(&rt, "history-tab-screenshots", "Screenshots", 1);
    assert_tab(&rt, "history-tab-recordings", "Recordings", 1);
    assert_tab(&rt, "history-tab-annotations", "Annotations", 2);
    frame(&mut rt, "dark-all");
    press(&mut rt, "history-tab-screenshots");
    assert_eq!(rows(&rt.state).len(), 1);
    assert_eq!(rows(&rt.state)[0].kind(), Filter::Screenshots);
    assert_tab(&rt, "history-tab-all", "All", total);
    assert_tab(&rt, "history-tab-dictations", "Dictations", dictations);
    assert_tab(&rt, "history-tab-screenshots", "Screenshots", 1);
    frame(&mut rt, "dark-screenshots");
    press(&mut rt, "history-tab-all");
    assert_eq!(rows(&rt.state).len(), total);
    frame(&mut rt, "dark-restored");
    press(&mut rt, "history-search");
    rt.paste("older dictation");
    settle(&mut rt);
    rt.state.history.reload(false);
    settle(&mut rt);
    assert_eq!(rows(&rt.state).len(), 1);
    assert!(rt.find("history-entry1").is_some());
    assert_tab(&rt, "history-tab-all", "All", 1);
    assert_tab(&rt, "history-tab-dictations", "Dictations", 1);
    assert_tab(&rt, "history-tab-screenshots", "Screenshots", 0);
    assert_tab(&rt, "history-tab-recordings", "Recordings", 0);
    assert_tab(&rt, "history-tab-annotations", "Annotations", 0);
    frame(&mut rt, "dark-search");
    drop(rt);
    drop(h);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn empty_filter_tab_keeps_rail_mounted_and_restores_all() {
    let mut ui = window::scenes::mac_fixture();
    ui.settings.capture.enabled = true;
    ui.settings.labs.capture = true;
    ui.pane = Destination::History;
    ui.history = HistoryPane::fixture();
    ui.history.unified.enabled = true;
    ui.captures = captures::CapturesPane::fixture_empty();
    let dictations = ui.history.entries.len();
    assert!(dictations > 0);
    let mut rt = open_runtime(ui);
    assert_tab(&rt, "history-tab-all", "All", dictations);
    assert_tab(&rt, "history-tab-dictations", "Dictations", dictations);
    assert_tab(&rt, "history-tab-recordings", "Recordings", 0);
    assert_tab(&rt, "history-tab-annotations", "Annotations", 0);
    #[cfg(target_os = "macos")]
    assert_tab(&rt, "history-tab-screenshots", "Screenshots", 0);
    #[cfg(not(target_os = "macos"))]
    assert!(rt.find("history-tab-screenshots").is_none());
    press(&mut rt, "history-tab-recordings");
    assert!(rows(&rt.state).is_empty());
    assert!(rt.find("history-filter-rail").is_some());
    assert!(rt.find("history-search").is_some());
    assert!(rt.find("history-empty").is_some());
    let shown: Vec<_> = rt.elements().into_iter().filter_map(|e| e.text).collect();
    assert!(shown.iter().any(|t| t == "No matching items"));
    assert!(!shown.iter().any(|t| t == "Nothing here yet"));
    assert_tab(&rt, "history-tab-all", "All", dictations);
    press(&mut rt, "history-tab-all");
    assert_eq!(rows(&rt.state).len(), dictations);
}

#[test]
fn filter_rail_follows_enabled_capture_modes() {
    let mut ui = window::scenes::mac_fixture();
    ui.settings.capture.enabled = false;
    ui.settings.labs.capture = false;
    ui.pane = Destination::History;
    ui.history = HistoryPane::fixture();
    ui.history.unified.enabled = true;
    ui.captures = captures::CapturesPane::fixture();
    let dictations = ui.history.entries.len();
    let mut rt = open_runtime(ui);
    // The Capture lab off hides every capture tab and the rail.
    assert!(rt.find("history-filter-rail").is_none());
    assert!(rt.find("history-tab-screenshots").is_none());
    assert!(rt.find("history-tab-recordings").is_none());
    assert!(rt.find("history-tab-annotations").is_none());
    rt.state.settings.labs.capture = true;
    settle(&mut rt);
    assert!(rt.find("history-filter-rail").is_some());
    assert_tab(&rt, "history-tab-dictations", "Dictations", dictations);
    assert_tab(&rt, "history-tab-recordings", "Recordings", 1);
    #[cfg(target_os = "macos")]
    {
        assert_tab(&rt, "history-tab-all", "All", dictations + 4);
        assert_tab(&rt, "history-tab-screenshots", "Screenshots", 2);
        assert_tab(&rt, "history-tab-annotations", "Annotations", 1);
        press(&mut rt, "history-tab-recordings");
        assert_eq!(rows(&rt.state).len(), 1);
    }
    #[cfg(not(target_os = "macos"))]
    {
        assert_tab(&rt, "history-tab-all", "All", dictations + 1);
        assert!(rt.find("history-tab-screenshots").is_none());
        assert!(rt.find("history-tab-annotations").is_none());

        // Turning Annotate on shows its tab; turning it back off from that
        // tab falls back to All instead of stranding History on a hidden
        // filter.
        rt.state.settings.capture.enabled = true;
        settle(&mut rt);
        assert_tab(&rt, "history-tab-annotations", "Annotations", 1);
        press(&mut rt, "history-tab-annotations");
        assert_eq!(rows(&rt.state).len(), 1);
        rt.state.settings.capture.enabled = false;
        settle(&mut rt);
        assert!(rt.find("history-tab-annotations").is_none());
        assert_tab(&rt, "history-tab-all", "All", dictations + 1);
        assert_eq!(rows(&rt.state).len(), dictations + 1);
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn non_mac_capture_rows_keep_annotations_and_recordings_without_screenshots() {
    let root = std::env::temp_dir().join(format!(
        "hex-non-mac-capture-rows-{}-{}",
        std::process::id(),
        crate::history::now_ms()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let now = crate::history::now_ms();
    let bundle = root.join("note.hexannotation");
    fs::create_dir_all(&bundle).unwrap();
    let manifest: scrawl_capture::model::ScrawlBundle = serde_json::from_value(serde_json::json!({
        "version": 1,
        "id": "annotation-1",
        "createdAtMs": now - 4_000,
        "durationMs": 3200,
        "target": {
            "mode": "display",
            "displayId": 1,
            "frame": {"x": 0, "y": 0, "width": 64, "height": 48, "scale": 1}
        },
        "transcript": {
            "source": "hex",
            "text": "Annotated words",
            "segments": [],
            "words": []
        },
        "keyframes": [],
        "strokes": [],
        "marks": [],
        "events": [],
        "contactSheet": "contact-sheet.png"
    }))
    .unwrap();
    scrawl_capture::bundle::publish(&bundle, &manifest).unwrap();

    let shot = root.join("Shot.png");
    let recording = root.join("Recording.mov");
    fs::write(&shot, []).unwrap();
    fs::write(&recording, []).unwrap();
    let mut index = saved::CaptureStore::open(root.join("index"));
    for (kind, file, at) in [
        (saved::CaptureKind::Shot, shot, now - 2_000),
        (saved::CaptureKind::Recording, recording, now - 1_000),
    ] {
        index
            .record(
                saved::CaptureDraft {
                    kind,
                    file,
                    size: [1280, 800],
                    duration_ms: 0,
                    words: String::new(),
                    timed: vec![],
                    thumbnail_png: vec![],
                },
                at,
            )
            .unwrap();
    }
    let sources = Sources {
        roots: vec![root.clone()],
        days: Some(7),
        library: false,
        recordings: true,
        annotate: true,
    };
    let (entries, _) = capture_rows_from(&sources, now, index.list("", now));
    assert_eq!(entries.len(), 2, "one annotation and one recording");
    assert!(entries.iter().any(|entry| {
        matches!(entry, Listed::Annotated(annotation) if annotation.manifest_id == "annotation-1")
    }));
    assert!(entries.iter().any(|entry| {
        matches!(
            entry,
            Listed::Saved(row) if row.kind == saved::CaptureKind::Recording
        )
    }));
    assert!(!entries.iter().any(|entry| {
        matches!(entry, Listed::Saved(row) if row.kind == saved::CaptureKind::Shot)
    }));
    let _ = fs::remove_dir_all(&root);
}
