use super::*;

#[test]
fn plans_keep_legacy_copy_only_and_new_defaults() {
    let defaults = StillPlan::from_settings(&ScreenshotSettings::default());
    assert!(!defaults.legacy_copy_only);
    assert!(defaults.save && defaults.copy && defaults.quick_access);
    assert_eq!(defaults.destination, DestinationChoice::None);
    assert!(!defaults.history);

    // A file saved before the new policy fields loads the old defaults.
    let old: ScreenshotSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(StillPlan::from_settings(&old), defaults);

    // Legacy Copy only ignores every new action, even if enabled.
    let copy_only: ScreenshotSettings = serde_json::from_str(
        r#"{"copy_only":true,"quick_access":true,"history_enabled":true,"save_file":true}"#,
    )
    .unwrap();
    let plan = StillPlan::from_settings(&copy_only);
    assert!(plan.legacy_copy_only && plan.copy);
    assert!(!plan.save && !plan.quick_access && !plan.history);
    assert_eq!(plan.destination, DestinationChoice::None);
    assert!(!plan.needs_backing_after_save());
    assert!(!plan.needs_preview());

    let movie = MoviePlan::from_settings(&ScreenshotSettings::default());
    assert!(movie.save && movie.quick_access);
    assert!(!movie.copy && !movie.open_editor);
}

#[test]
fn all_actions_share_one_artifact_id_and_use_the_user_export() {
    let (store, base) = setup("all");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.save_file = true;
    config.copy_file = true;
    config.quick_access = true;
    config.history_enabled = true;
    config.destination = ScreenshotDestination::Markup;
    let report = run_still(&store, &clipboard, &presenter, &history, &config).unwrap();
    let export = report.export.clone().unwrap();
    assert_eq!(report.backing.as_deref(), Some(export.as_path()));
    assert_eq!(report.kind, ArtifactKind::Still);
    assert!(report.failures.is_empty());
    for action in [
        DeliveryAction::Save,
        DeliveryAction::Copy,
        DeliveryAction::QuickAccess,
        DeliveryAction::History,
        DeliveryAction::Markup,
    ] {
        assert!(report.succeeded(action), "{action:?}");
    }
    assert_eq!(export.parent().unwrap(), base.join("exports"));
    let saved = std::fs::read(&export).unwrap();
    assert!(saved.starts_with(b"\x89PNG\r\n\x1a\n"));

    let board = clipboard.lock();
    assert_eq!(board.writes.len(), 1);
    match &board.writes[0] {
        ClipboardWrite::Still { bytes, file } => {
            assert_eq!(bytes, &saved);
            assert_eq!(file.as_deref(), Some(export.as_path()));
        }
        other => panic!("unexpected write {other:?}"),
    }
    drop(board);

    {
        let state = presenter.lock();
        assert_eq!(state.cards.len(), 1);
        let card = &state.cards[0];
        assert_eq!(card.id.as_str(), report.artifact_id.as_str());
        assert_eq!(card.kind, ArtifactKind::Still);
        assert_eq!(card.taken.path, export);
        assert!(card.recording.is_none());
        assert!(card.lease.is_none(), "durable exports carry no lease");
        assert_eq!(state.markup.len(), 1);
        assert_eq!(state.markup[0].0, report.artifact_id.as_str());
        assert_eq!(state.markup[0].1, saved);
    }
    {
        let state = history.lock();
        assert_eq!(state.legacy.len(), 1);
        assert_eq!(state.legacy[0].kind, CaptureKind::Shot);
        assert_eq!(state.legacy[0].file, export);
        assert_eq!(state.archives.len(), 1);
        let archive = &state.archives[0];
        assert_eq!(archive.id.as_str(), report.artifact_id.as_str());
        assert_eq!(archive.bytes, saved);
        assert_eq!(archive.extension, "png");
        assert_eq!((archive.preview.width, archive.preview.height), (8, 4));
        assert!(archive.bytes.starts_with(b"\x89PNG"));
    }
    assert_eq!(temp_dirs(&store), 0, "no temporary when the export exists");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn save_off_copy_file_uses_a_private_temp_until_the_pasteboard_moves() {
    use std::os::unix::fs::PermissionsExt;
    let (store, base) = setup("save-off-copy");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.copy_file = true;
    let report = run_still(&store, &clipboard, &presenter, &history, &config).unwrap();
    assert!(report.export.is_none());
    let backing = report.backing.clone().unwrap();
    assert!(backing.starts_with(store.root()));
    assert!(backing.exists());
    assert!(report.succeeded(DeliveryAction::Copy));
    assert!(
        !base.join("exports").exists(),
        "save off must not create the folder"
    );
    let dir_mode = std::fs::metadata(backing.parent().unwrap())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    let file_mode = std::fs::metadata(&backing).unwrap().permissions().mode() & 0o777;
    assert_eq!((dir_mode, file_mode), (0o700, 0o600));
    let bytes_written = {
        let board = clipboard.lock();
        assert_eq!(board.writes.len(), 1);
        match &board.writes[0] {
            ClipboardWrite::Still { bytes, file } => {
                assert_eq!(file.as_deref(), Some(backing.as_path()));
                assert!(bytes.starts_with(b"\x89PNG"));
                bytes.len()
            }
            other => panic!("unexpected write {other:?}"),
        }
    };
    assert!(bytes_written > 0);
    assert!(presenter.lock().cards.is_empty());
    assert!(presenter.lock().notices.is_empty());
    assert!(
        history.lock().legacy.is_empty(),
        "temp paths never enter legacy history"
    );
    assert!(history.lock().archives.is_empty());
    assert_eq!(store.clipboard_hold_paths(), vec![backing.clone()]);
    let count = clipboard.change_count();
    assert!(store.reconcile_clipboard(&ClipboardSnapshot {
        change_count: count,
        file_urls: vec![backing.clone()],
    }));
    assert!(backing.exists(), "hold is tied to the current change count");
    assert!(!store.reconcile_clipboard(&ClipboardSnapshot {
        change_count: count + 1,
        file_urls: Vec::new(),
    }));
    assert!(!backing.exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn save_failure_falls_back_independently_for_copy_card_history_and_markup() {
    let (store, base) = setup("save-failure");
    let broken_folder = base.join("not-a-folder");
    std::fs::write(&broken_folder, b"file").unwrap();
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.folder = Some(broken_folder);
    config.save_file = true;
    config.copy_file = true;
    config.quick_access = true;
    config.history_enabled = true;
    config.destination = ScreenshotDestination::Markup;
    let report = run_still(&store, &clipboard, &presenter, &history, &config).unwrap();
    assert!(report.export.is_none());
    assert!(report.failure(DeliveryAction::Save).is_some());
    assert!(matches!(
        &report.failures[0],
        ActionFailure {
            action: DeliveryAction::Save,
        }
    ));
    assert!(!report.all_failed());
    assert!(report.succeeded(DeliveryAction::Copy));
    assert!(report.succeeded(DeliveryAction::QuickAccess));
    assert!(report.succeeded(DeliveryAction::History));
    assert!(report.succeeded(DeliveryAction::Markup));
    let backing = report.backing.clone().unwrap();
    assert!(backing.starts_with(store.root()));
    assert!(backing.exists());
    assert!(
        history.lock().legacy.is_empty(),
        "failed export is not legacy history"
    );
    assert_eq!(history.lock().archives.len(), 1);
    let board = clipboard.lock();
    match &board.writes[0] {
        ClipboardWrite::Still { file, .. } => {
            assert_eq!(file.as_deref(), Some(backing.as_path()));
        }
        other => panic!("unexpected write {other:?}"),
    }
    drop(board);
    assert_eq!(presenter.lock().cards[0].taken.path, backing);
    assert!(presenter.lock().cards[0].lease.is_some());
    assert!(
        backing.exists(),
        "card and clipboard still lease the fallback"
    );
    let count = clipboard.change_count();
    drop(report);
    presenter.dismiss_cards();
    assert_eq!(store.clipboard_hold_paths(), vec![backing.clone()]);
    assert!(store.reconcile_clipboard(&ClipboardSnapshot {
        change_count: count,
        file_urls: vec![backing.clone()],
    }));
    assert!(!store.reconcile_clipboard(&ClipboardSnapshot {
        change_count: count + 1,
        file_urls: Vec::new(),
    }));
    assert!(!backing.exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn copy_failure_never_prevents_save_card_history_or_pin() {
    let (store, base) = setup("copy-failure");
    let clipboard = FakeClipboard::failing_still();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.save_file = true;
    config.copy_file = true;
    config.quick_access = true;
    config.history_enabled = true;
    config.destination = ScreenshotDestination::Pin;
    let report = run_still(&store, &clipboard, &presenter, &history, &config).unwrap();
    assert!(report.failure(DeliveryAction::Copy).is_some());
    assert!(report.succeeded(DeliveryAction::Save));
    assert!(report.succeeded(DeliveryAction::QuickAccess));
    assert!(report.succeeded(DeliveryAction::History));
    assert!(report.succeeded(DeliveryAction::Pin));
    assert!(!report.all_failed());
    assert!(report.export.as_ref().unwrap().exists());
    assert_eq!(presenter.lock().cards.len(), 1);
    assert_eq!(presenter.lock().pins.len(), 1);
    assert!(presenter.lock().pins[0].existed);
    assert!(!presenter.lock().pins[0].leased);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn markup_failure_is_partial_when_the_card_succeeds_and_card_release_removes_temp() {
    let (store, base) = setup("markup-failure");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    presenter.lock().fail_markup = true;
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.quick_access = true;
    config.destination = ScreenshotDestination::Markup;
    let report = run_still(&store, &clipboard, &presenter, &history, &config).unwrap();
    assert!(report.failure(DeliveryAction::Markup).is_some());
    assert!(report.succeeded(DeliveryAction::QuickAccess));
    assert!(!report.all_failed());
    let backing = report.backing.clone().unwrap();
    assert!(backing.exists(), "card holds the temporary lease");
    assert_eq!(presenter.lock().cards.len(), 1);
    drop(report);
    presenter.dismiss_cards();
    assert!(
        !backing.exists(),
        "dismissing the only card releases the temp"
    );
    assert_eq!(temp_dirs(&store), 0);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn save_only_failure_is_total_and_no_usable_output_is_rejected() {
    let (store, base) = setup("total-failure");
    let broken = base.join("not-a-folder");
    std::fs::write(&broken, b"file").unwrap();
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.folder = Some(broken);
    config.save_file = true;
    let report = run_still(&store, &clipboard, &presenter, &history, &config).unwrap();
    assert!(report.all_failed());
    assert_eq!(report.attempted, vec![DeliveryAction::Save]);
    assert!(report.succeeded.is_empty());
    assert_eq!(report.failed_actions(), "save");
    assert_eq!(temp_dirs(&store), 0);
    assert!(presenter.lock().cards.is_empty());

    config.save_file = false;
    let error = run_still(&store, &clipboard, &presenter, &history, &config).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("no screenshot output is enabled")
    );
    assert!(clipboard.lock().writes.is_empty());
    assert_eq!(temp_dirs(&store), 0);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn history_does_not_depend_on_the_card_being_shown() {
    let (store, base) = setup("history-no-card");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    presenter.lock().fail_card = true;
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.quick_access = true;
    config.history_enabled = true;
    let report = run_still(&store, &clipboard, &presenter, &history, &config).unwrap();
    assert!(report.failure(DeliveryAction::QuickAccess).is_some());
    assert!(report.succeeded(DeliveryAction::History));
    assert_eq!(history.lock().archives.len(), 1);
    assert_eq!(
        history.lock().archives[0].id.as_str(),
        report.artifact_id.as_str()
    );
    assert!(!report.all_failed());
    assert_eq!(temp_dirs(&store), 0, "failed card dropped its lease");

    // Archive-only still: no file, card, or clipboard write at all.
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.history_enabled = true;
    let report = run_still(&store, &clipboard, &presenter, &history, &config).unwrap();
    assert!(report.succeeded(DeliveryAction::History));
    assert!(report.backing.is_none());
    assert_eq!(history.lock().archives.len(), 1);
    assert!(clipboard.lock().writes.is_empty());
    assert!(presenter.lock().cards.is_empty());
    assert_eq!(temp_dirs(&store), 0);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn history_archive_failure_is_reported_but_copy_and_card_still_succeed() {
    let (store, base) = setup("archive-fail");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    history.lock().fail_archive = true;
    let mut config = settings(&base);
    config.quick_access = true;
    config.copy_file = true;
    config.history_enabled = true;
    let report = run_still(&store, &clipboard, &presenter, &history, &config).unwrap();
    assert!(report.failure(DeliveryAction::History).is_some());
    assert!(report.succeeded(DeliveryAction::Copy));
    assert!(report.succeeded(DeliveryAction::QuickAccess));
    assert!(!report.all_failed());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn pin_opens_the_temp_synchronously_then_releases_it() {
    let (store, base) = setup("pin");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.destination = ScreenshotDestination::Pin;
    let report = run_still(&store, &clipboard, &presenter, &history, &config).unwrap();
    assert!(report.succeeded(DeliveryAction::Pin));
    let state = presenter.lock();
    let pin = &state.pins[0];
    assert!(pin.existed && pin.leased);
    assert_eq!(pin.id, report.artifact_id.as_str());
    assert_eq!(Some(&pin.path), report.backing.as_ref());
    assert!(!pin.path.exists(), "sync pin open releases after return");
    drop(state);
    assert_eq!(temp_dirs(&store), 0);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn legacy_copy_only_copies_image_bytes_without_file_card_history_or_temp() {
    let (store, base) = setup("copy-only");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.copy_only = true;
    config.save_file = true;
    config.copy_file = true;
    config.quick_access = true;
    config.history_enabled = true;
    config.destination = ScreenshotDestination::Markup;
    let report = run_still(&store, &clipboard, &presenter, &history, &config).unwrap();
    assert!(report.succeeded(DeliveryAction::Copy));
    assert_eq!(report.attempted, vec![DeliveryAction::Copy]);
    assert!(report.export.is_none());
    assert!(report.backing.is_none());
    assert!(!base.join("exports").exists());
    let board = clipboard.lock();
    assert_eq!(board.writes.len(), 1);
    match &board.writes[0] {
        ClipboardWrite::Still { bytes, file } => {
            assert!(file.is_none(), "legacy Copy only has no file URL");
            assert!(bytes.starts_with(b"\x89PNG"));
        }
        other => panic!("unexpected write {other:?}"),
    }
    drop(board);
    assert_eq!(presenter.lock().notices, vec!["Copied"]);
    assert!(presenter.lock().cards.is_empty());
    assert!(presenter.lock().markup.is_empty());
    assert!(history.lock().legacy.is_empty());
    assert!(history.lock().archives.is_empty());
    assert_eq!(temp_dirs(&store), 0);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn no_card_requested_means_no_card_event() {
    let (store, base) = setup("no-card");
    let clipboard = FakeClipboard::default();
    let presenter = FakePresenter::default();
    let history = FakeHistory::default();
    let mut config = settings(&base);
    config.save_file = true;
    config.copy_file = true;
    let report = run_still(&store, &clipboard, &presenter, &history, &config).unwrap();
    assert!(presenter.lock().cards.is_empty());
    assert!(report.succeeded(DeliveryAction::Save));
    assert!(report.succeeded(DeliveryAction::Copy));
    assert!(!report.succeeded(DeliveryAction::QuickAccess));
    assert_eq!(report.attempted.len(), 2);
    let _ = std::fs::remove_dir_all(&base);
}
