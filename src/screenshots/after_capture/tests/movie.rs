use super::*;

#[test]
fn movie_delivery_muxes_once_and_shares_one_id_across_all_consumers() {
    use std::cell::Cell;
    let (store, base) = setup("movie-all");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.record_save_file = true;
    config.record_copy_file = true;
    config.record_quick_access = true;
    config.record_open_editor = true;
    let plan = MoviePlan::from_settings(&config);
    let writes = Cell::new(0);
    let poster_path = std::cell::RefCell::new(None);
    let runtime = Runtime {
        temp: Some(&store),
        clipboard: &clipboard,
        presenter: &presenter,
        history: &history,
        watch_clipboard: false,
    };
    let report = deliver_movie(
        &runtime,
        plan,
        &base.join("exports"),
        words(),
        |path| {
            writes.set(writes.get() + 1);
            std::fs::write(path, b"movie")?;
            Ok(MovieWrite { mux_failed: false })
        },
        |path| {
            *poster_path.borrow_mut() = Some(path.to_path_buf());
            Ok(sample_poster_with(path, 900, Some(5), 2))
        },
    )
    .unwrap();
    assert_eq!(
        writes.get(),
        1,
        "mux/copy runs once into the private backing"
    );
    let export = report.export.clone().unwrap();
    assert_eq!(report.backing.as_deref(), Some(export.as_path()));
    assert_eq!(poster_path.borrow().as_deref(), Some(export.as_path()));
    assert!(export.exists());
    assert!(
        export
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("Hex Recording ")
    );
    assert_eq!(std::fs::read(&export).unwrap(), b"movie");
    assert!(report.failures.is_empty());
    for action in [
        DeliveryAction::Save,
        DeliveryAction::Copy,
        DeliveryAction::QuickAccess,
        DeliveryAction::MovieEditor,
    ] {
        assert!(report.succeeded(action), "{action:?}");
    }
    assert_eq!(
        clipboard.lock().writes,
        vec![ClipboardWrite::File(export.clone())]
    );
    {
        let state = presenter.lock();
        assert_eq!(state.cards.len(), 1);
        let card = &state.cards[0];
        assert_eq!(card.id.as_str(), report.artifact_id.as_str());
        assert_eq!(card.kind, ArtifactKind::Recording);
        assert_eq!(card.taken.path, export);
        assert!(card.lease.is_none());
        let recording = card.recording.as_ref().unwrap();
        assert_eq!(recording.duration_ms, 900);
        assert_eq!(recording.bytes, Some(5), "durable export's byte length");
        assert!(
            recording.has_audio,
            "two audio tracks mean audio is present"
        );
        assert_eq!(recording.words, words());
        assert_eq!(state.editors.len(), 1);
        let editor = &state.editors[0];
        assert_eq!(editor.id, report.artifact_id.as_str());
        assert_eq!(editor.path, export);
        assert!(editor.existed);
        assert_eq!(editor.words, words());
    }
    {
        let state = history.lock();
        assert_eq!(
            state.archives.len(),
            0,
            "recordings stay out of private archive"
        );
        assert_eq!(state.legacy.len(), 1);
        let legacy = &state.legacy[0];
        assert_eq!(legacy.kind, CaptureKind::Recording);
        assert_eq!(legacy.file, export);
        assert_eq!(legacy.size, [4, 2]);
        assert_eq!(legacy.duration_ms, 900);
        assert_eq!(legacy.preview.width, 2);
        assert_eq!(legacy.preview.height, 1);
        assert_eq!(legacy.timed.len(), 2);
        assert_eq!(legacy.timed[0].text, "hello");
    }
    assert_eq!(temp_dirs(&store), 0, "export removed the temporary backing");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn movie_export_failure_keeps_private_temp_for_copy_card_and_editor() {
    use std::os::unix::fs::PermissionsExt;
    let (store, base) = setup("movie-export-fail");
    let broken = base.join("not-a-folder");
    std::fs::write(&broken, b"file").unwrap();
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    presenter.lock().keep_editor_leases = true;
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.record_save_file = true;
    config.record_copy_file = true;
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
    let report = deliver_movie(
        &runtime,
        plan,
        &broken,
        words(),
        |path| {
            std::fs::write(path, b"movie")?;
            Ok(MovieWrite::default())
        },
        |path| Ok(sample_poster_with(path, 400, Some(5), 1)),
    )
    .unwrap();
    assert!(report.failure(DeliveryAction::Save).is_some());
    assert!(report.export.is_none());
    assert!(report.succeeded(DeliveryAction::Copy));
    assert!(report.succeeded(DeliveryAction::QuickAccess));
    assert!(report.succeeded(DeliveryAction::MovieEditor));
    assert!(!report.all_failed());
    let backing = report.backing.clone().unwrap();
    assert!(backing.starts_with(store.root()));
    assert!(backing.exists());
    let mode = std::fs::metadata(&backing).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    assert_eq!(
        clipboard.lock().writes,
        vec![ClipboardWrite::File(backing.clone())]
    );
    {
        let state = presenter.lock();
        let card = &state.cards[0];
        assert_eq!(card.taken.path, backing);
        assert!(card.lease.is_some());
        let recording = card.recording.as_ref().unwrap();
        assert_eq!(recording.bytes, Some(5), "temporary backing's byte length");
        assert!(recording.has_audio);
        assert_eq!(state.editors[0].path, backing);
        assert!(state.editors[0].existed);
        assert!(state.editors[0].path.is_file());
    }
    assert!(history.lock().legacy.is_empty());
    drop(report);
    // Card, editor and clipboard each retain the backing until released.
    presenter.dismiss_cards();
    assert!(backing.exists(), "editor still holds it");
    presenter.release_held();
    assert!(backing.exists(), "clipboard still holds it");
    assert_eq!(store.clipboard_hold_paths(), vec![backing.clone()]);
    // Reconcile with the exact held count still keeps; moving releases.
    assert!(store.reconcile_clipboard(&ClipboardSnapshot {
        change_count: clipboard.change_count(),
        file_urls: vec![backing.clone()],
    }));
    assert!(backing.exists());
    assert!(!store.reconcile_clipboard(&ClipboardSnapshot {
        change_count: clipboard.change_count() + 1,
        file_urls: Vec::new(),
    }));
    assert!(!backing.exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn movie_mux_failure_signals_error_and_still_delivers_silent_export() {
    let (store, base) = setup("movie-mux-fail");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.record_save_file = true;
    config.record_quick_access = true;
    let plan = MoviePlan::from_settings(&config);
    let runtime = Runtime {
        temp: Some(&store),
        clipboard: &clipboard,
        presenter: &presenter,
        history: &history,
        watch_clipboard: false,
    };
    let report = deliver_movie(
        &runtime,
        plan,
        &base.join("exports"),
        words(),
        |path| {
            std::fs::write(path, b"silent movie")?;
            Ok(MovieWrite { mux_failed: true })
        },
        |path| Ok(sample_poster_with(path, 100, Some(12), 0)),
    )
    .unwrap();
    assert!(report.mux_failed);
    assert_eq!(presenter.lock().error_tones, 1);
    assert!(report.succeeded(DeliveryAction::Save));
    assert!(report.succeeded(DeliveryAction::QuickAccess));
    assert!(!report.all_failed());
    assert!(report.export.as_deref().unwrap().exists());
    {
        let state = presenter.lock();
        let recording = state.cards[0].recording.as_ref().unwrap();
        assert_eq!(recording.bytes, Some(12));
        assert!(
            !recording.has_audio,
            "fallback carries the final probe's audio, not the mux failure"
        );
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn movie_mux_failure_keeps_audio_detected_in_final_fallback() {
    let (store, base) = setup("movie-mux-fail-audio");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.record_save_file = true;
    config.record_quick_access = true;
    let plan = MoviePlan::from_settings(&config);
    let runtime = Runtime {
        temp: Some(&store),
        clipboard: &clipboard,
        presenter: &presenter,
        history: &history,
        watch_clipboard: false,
    };
    let report = deliver_movie(
        &runtime,
        plan,
        &base.join("exports"),
        words(),
        |path| {
            std::fs::write(path, b"fallback movie")?;
            Ok(MovieWrite { mux_failed: true })
        },
        |path| Ok(sample_poster_with(path, 200, Some(14), 1)),
    )
    .unwrap();
    assert!(report.mux_failed);
    assert_eq!(presenter.lock().error_tones, 1);
    let export = report.export.clone().unwrap();
    assert!(export.exists());
    {
        let state = presenter.lock();
        let card = &state.cards[0];
        assert_eq!(card.taken.path, export);
        let recording = card.recording.as_ref().unwrap();
        assert_eq!(recording.bytes, Some(14));
        assert!(
            recording.has_audio,
            "an audio track in the fallback file still counts"
        );
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn movie_missing_final_size_does_not_block_quick_access() {
    let (store, base) = setup("movie-unknown-size");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.record_quick_access = true;
    let plan = MoviePlan::from_settings(&config);
    let runtime = Runtime {
        temp: Some(&store),
        clipboard: &clipboard,
        presenter: &presenter,
        history: &history,
        watch_clipboard: false,
    };
    let report = deliver_movie(
        &runtime,
        plan,
        &base.join("exports"),
        words(),
        |path| {
            std::fs::write(path, b"movie")?;
            Ok(MovieWrite::default())
        },
        |path| Ok(sample_poster_with(path, 700, None, 1)),
    )
    .unwrap();
    assert!(report.succeeded(DeliveryAction::QuickAccess));
    let backing = report.backing.clone().unwrap();
    assert!(backing.starts_with(store.root()));
    {
        let state = presenter.lock();
        let card = &state.cards[0];
        assert_eq!(card.taken.path, backing);
        assert!(card.lease.is_some());
        let recording = card.recording.as_ref().unwrap();
        assert_eq!(recording.duration_ms, 700);
        assert_eq!(recording.bytes, None);
        assert!(recording.has_audio);
    }
    presenter.dismiss_cards();
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn movie_poster_failure_does_not_block_copy_or_editor() {
    let (store, base) = setup("movie-poster-fail");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.record_copy_file = true;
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
    let report = deliver_movie(
        &runtime,
        plan,
        &base.join("exports"),
        words(),
        |path| {
            std::fs::write(path, b"movie")?;
            Ok(MovieWrite::default())
        },
        |_| anyhow::bail!("no frames"),
    )
    .unwrap();
    assert!(report.failure(DeliveryAction::QuickAccess).is_some());
    assert!(report.succeeded(DeliveryAction::Copy));
    assert!(report.succeeded(DeliveryAction::MovieEditor));
    assert!(!report.all_failed());
    let backing = report.backing.clone().unwrap();
    assert!(backing.exists());
    assert_eq!(
        clipboard.lock().writes,
        vec![ClipboardWrite::File(backing.clone())]
    );
    let _ = store.reconcile_clipboard(&ClipboardSnapshot {
        change_count: clipboard.change_count() + 1,
        file_urls: Vec::new(),
    });
    assert!(!backing.exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn movie_copy_only_save_off_uses_temp_url_until_change_and_rejects_no_actions() {
    let (store, base) = setup("movie-copy-only");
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
    let poster_called = std::cell::Cell::new(false);
    let report = deliver_movie(
        &runtime,
        plan.clone(),
        &base.join("exports"),
        words(),
        |path| {
            std::fs::write(path, b"movie")?;
            Ok(MovieWrite::default())
        },
        |path| {
            poster_called.set(true);
            Ok(sample_poster(path, 100))
        },
    )
    .unwrap();
    assert!(!poster_called.get(), "copy-only needs no poster extraction");
    let backing = report.backing.clone().unwrap();
    assert!(backing.starts_with(store.root()));
    assert!(backing.exists());
    assert_eq!(
        clipboard.lock().writes,
        vec![ClipboardWrite::File(backing.clone())]
    );
    assert!(presenter.lock().cards.is_empty());
    assert!(!base.join("exports").exists());
    let _ = store.reconcile_clipboard(&ClipboardSnapshot {
        change_count: clipboard.change_count() + 1,
        file_urls: Vec::new(),
    });
    assert!(!backing.exists());

    let empty = MoviePlan::from_settings(&settings(&base));
    assert!(!empty.any_action());
    let error = deliver_movie(
        &runtime,
        empty,
        &base.join("exports"),
        words(),
        |_| panic!("must not write"),
        |_| panic!("must not probe"),
    )
    .unwrap_err();
    assert!(error.to_string().contains("no recording output is enabled"));
    assert_eq!(temp_dirs(&store), 0);
    let _ = std::fs::remove_dir_all(&base);
}
