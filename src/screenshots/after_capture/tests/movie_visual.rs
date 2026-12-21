use super::*;

fn visual_inputs(base: &Path) -> Vec<crate::screenshots::recording::VisualSourceFile> {
    use crate::screenshots::recording::{VisualKind, VisualSourceFile};
    let clean = base.join("recording.mp4");
    std::fs::write(&clean, b"clean-data").unwrap();
    let camera = base.join("camera.mov");
    std::fs::write(&camera, b"camera-data").unwrap();
    let effects = base.join("effects.json");
    std::fs::write(&effects, b"effects-data").unwrap();
    vec![
        VisualSourceFile {
            file: clean,
            kind: VisualKind::Clean,
            offset_ms: 0,
        },
        VisualSourceFile {
            file: camera,
            kind: VisualKind::Camera,
            offset_ms: -45,
        },
        VisualSourceFile {
            file: effects,
            kind: VisualKind::Effects,
            offset_ms: 0,
        },
    ]
}

#[test]
fn movie_delivery_forwards_audio_and_visual_sources() {
    use crate::history::captures::RecordingSourceKind;
    use crate::screenshots::recording::{MovieSources, VisualKind, VisualSources};

    let (store, base) = setup("movie-sources-visual-forward");
    let audio = source_files(&base);
    let visuals = visual_inputs(&base);
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    history.lock().issue_recording_receipt = true;
    let mut config = settings(&base);
    config.record_save_file = true;
    config.record_quick_access = true;
    config.record_open_editor = true;
    let plan = MoviePlan::from_settings(&config);
    let runtime = Runtime {
        temp: Some(&store),
        clipboard: &clipboard,
        presenter: &presenter,
        history: &history,
        watch_clipboard: false,
    };
    let source_inputs = MovieSources {
        audio,
        visuals: VisualSources::from_files(visuals),
        notify_failure: true,
    };
    let report = deliver_movie(
        &runtime,
        plan,
        &base.join("exports"),
        words(),
        source_inputs,
        |path| {
            std::fs::write(path, b"movie")?;
            Ok(MovieWrite::default())
        },
        |path| Ok(sample_poster(path, 400)),
    )
    .unwrap();
    let export = report.export.clone().unwrap();
    assert!(!report.source_handoff_failed);
    {
        let state = history.lock();
        assert_eq!(state.recording_drafts.len(), 1);
        let draft = &state.recording_drafts[0];
        assert_eq!(
            draft.files.iter().map(|file| file.kind).collect::<Vec<_>>(),
            vec![
                RecordingSourceKind::Mic,
                RecordingSourceKind::System,
                RecordingSourceKind::Clean,
                RecordingSourceKind::Camera,
                RecordingSourceKind::Effects,
            ]
        );
        assert_eq!(
            draft
                .files
                .iter()
                .map(|file| file.offset_ms)
                .collect::<Vec<_>>(),
            vec![-140, 25, 0, -45, 0]
        );
    }
    let found = lookup_registered(&export).expect("live visual source lease");
    assert_eq!(found.files.len(), 2);
    let stored = found.visual().files();
    assert_eq!(stored.len(), 3);
    assert_eq!(
        stored.iter().map(|file| file.kind).collect::<Vec<_>>(),
        vec![VisualKind::Clean, VisualKind::Camera, VisualKind::Effects]
    );
    assert_eq!(
        stored.iter().map(|file| file.offset_ms).collect::<Vec<_>>(),
        vec![0, -45, 0]
    );
    let effects = found
        .visual()
        .file(VisualKind::Effects)
        .expect("effects source");
    assert_eq!(std::fs::read(&effects.file).unwrap(), b"effects-data");
    let source_dir = stored[0].file.parent().unwrap().to_path_buf();
    drop(found);
    drop(report);
    presenter.dismiss_cards();
    presenter.release_held();
    assert!(lookup_registered(&export).is_none());
    assert!(!source_dir.exists());
    assert_eq!(temp_dirs(&store), 0);
    assert!(export.is_file());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn movie_write_failure_notifies_finish_failure_only_for_hud_deliveries() {
    use crate::screenshots::recording::MovieSources;
    use crate::screenshots::recording::sources::FINISH_FAILURE_NOTICE;

    for hud in [false, true] {
        let (store, base) = setup(if hud {
            "movie-hud-write-fail"
        } else {
            "movie-legacy-write-fail"
        });
        let clipboard = FakeClipboard::default();
        let presenter = FakePresenter::default();
        let history = FakeHistory::default();
        let mut config = settings(&base);
        config.record_copy_file = true;
        let plan = MoviePlan::from_settings(&config);
        let runtime = Runtime {
            temp: Some(&store),
            clipboard: &clipboard,
            presenter: &presenter,
            history: &history,
            watch_clipboard: false,
        };
        let inputs = MovieSources {
            notify_failure: hud,
            ..MovieSources::default()
        };
        let error = deliver_movie(
            &runtime,
            plan,
            &base.join("exports"),
            words(),
            inputs,
            |_| anyhow::bail!("synthetic bake failure"),
            |_| panic!("poster must not run after a failed write"),
        )
        .unwrap_err();
        assert!(error.to_string().contains("synthetic bake failure"));
        let notices = &presenter.lock().notices;
        if hud {
            assert_eq!(notices, &[FINISH_FAILURE_NOTICE]);
        } else {
            assert!(
                notices.is_empty(),
                "legacy write failures keep old behavior"
            );
        }
        assert!(clipboard.lock().writes.is_empty());
        assert_eq!(temp_dirs(&store), 0);
        let _ = std::fs::remove_dir_all(&base);
    }
}
