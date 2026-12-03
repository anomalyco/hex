//! Preparing a transcription model for the local API: the catalog rows it lists, the
//! selection it validates, and the server-sent events that report a download.

use super::*;

pub(super) fn model_prepare_path(path: &str) -> Option<&str> {
    let id = path.strip_prefix("/models/")?.strip_suffix("/prepare")?;
    (!id.is_empty() && !id.contains('/')).then_some(id)
}

pub(super) fn model_infos(path: &str) -> std::result::Result<Vec<ModelInfo>, &'static str> {
    let language = selection_query(path)?.into_language();
    if !crate::transcription::models::is_known_language(&language) {
        return Err("unsupported-language");
    }
    Ok(crate::transcription::readiness::catalog_models(&language)
        .into_iter()
        .map(|model| ModelInfo {
            id: model.id_str,
            name: model.name,
            installed: model.readiness.installed,
            verified: model.readiness.verified,
            managed: model.managed,
            download_bytes: model.download_bytes,
            languages: model.languages,
            supports_language_detection: model.supports_language_detection,
            source: model.source,
        })
        .collect())
}

pub(super) fn installation_selection(
    model: &crate::transcription::models::ModelDefinition,
    path: &str,
) -> std::result::Result<crate::transcription::models::TranscriptionSelection, &'static str> {
    let query = selection_query(path)?;
    validate_selection(model.id, query.into_language())
}

pub(super) fn stream_model_prepare(
    stream: &mut TcpStream,
    model: crate::transcription::models::ModelRef,
    selection: crate::transcription::models::TranscriptionSelection,
    preparing: Arc<AtomicBool>,
    shutdown: &AtomicBool,
    transcription: crate::transcription::service::TranscriptionServiceHandle,
) {
    let preparer: ModelPreparer = Box::new({
        let model = model.clone();
        move |canceled, downloaded, stage| {
            if model.runtime.is_gguf() {
                crate::transcription::models::download_with_stage_progress(
                    &model,
                    &canceled,
                    &downloaded,
                    &stage,
                )?;
            }
            if canceled.load(Ordering::Acquire) {
                bail!("model preparation canceled");
            }
            crate::transcription::models::ModelPreparationStage::Loading.store(&stage);
            transcription
                .prepare(selection, canceled)
                .map_err(|error| eyre!("model preparation failed: {error:?}"))
        }
    });
    stream_model_prepare_with(stream, model, preparing, shutdown, preparer);
}

pub(super) fn stream_model_prepare_with(
    stream: &mut TcpStream,
    model: crate::transcription::models::ModelRef,
    preparing: Arc<AtomicBool>,
    shutdown: &AtomicBool,
    preparer: ModelPreparer,
) {
    if let Err(error) = write_sse_headers(stream) {
        preparing.store(false, Ordering::Release);
        tracing::debug!(%error, "model preparation client disconnected before streaming");
        return;
    }
    let canceled = Arc::new(AtomicBool::new(false));
    let downloaded = Arc::new(AtomicU64::new(0));
    let initial_stage = if matches!(
        &model.runtime,
        crate::transcription::models::ModelRuntime::AppleSpeech
    ) {
        crate::transcription::models::ModelPreparationStage::Loading as u8
    } else {
        crate::transcription::models::ModelPreparationStage::Downloading as u8
    };
    let stage = Arc::new(AtomicU8::new(initial_stage));
    let (result_sender, result_receiver) = mpsc::sync_channel(1);
    let guard = PrepareGuard(preparing);
    let worker = thread::spawn({
        let canceled = canceled.clone();
        let downloaded = downloaded.clone();
        let stage = stage.clone();
        move || {
            let _guard = guard;
            let result = preparer(canceled, downloaded, stage);
            let _ = result_sender.send(result);
        }
    });

    let mut last_stage = None;
    let mut last_downloaded = u64::MAX;
    let mut last_heartbeat = Instant::now();
    let total_bytes = model.download_bytes().unwrap_or(0);
    let mut connected = true;
    let mut finished = None;
    let result = loop {
        if shutdown.load(Ordering::Acquire) {
            canceled.store(true, Ordering::Release);
            connected = false;
            break None;
        }
        let current_stage = crate::transcription::models::ModelPreparationStage::load(&stage);
        let current_downloaded = downloaded.load(Ordering::Relaxed);
        let progress = match current_stage {
            crate::transcription::models::ModelPreparationStage::Downloading
                if last_stage != Some(current_stage) || last_downloaded != current_downloaded =>
            {
                Some(serde_json::json!({
                    "type": "downloading",
                    "downloadedBytes": current_downloaded,
                    "totalBytes": total_bytes,
                }))
            }
            crate::transcription::models::ModelPreparationStage::Verifying
                if last_stage != Some(current_stage) =>
            {
                Some(serde_json::json!({ "type": "verifying" }))
            }
            crate::transcription::models::ModelPreparationStage::Loading
                if last_stage != Some(current_stage) =>
            {
                Some(serde_json::json!({ "type": "loading" }))
            }
            _ => None,
        };
        if let Some(progress) = progress
            && let Err(error) = write_sse(stream, &progress)
        {
            tracing::debug!(%error, "model preparation client disconnected");
            canceled.store(true, Ordering::Release);
            connected = false;
            break None;
        }
        last_stage = Some(current_stage);
        last_downloaded = current_downloaded;
        // The last stage has been reported, so a finished result ends here.
        if let Some(result) = finished.take() {
            break Some(result);
        }
        if last_heartbeat.elapsed() >= Duration::from_secs(5) {
            if stream.write_all(b": keep-alive\n\n").is_err() || stream.flush().is_err() {
                canceled.store(true, Ordering::Release);
                connected = false;
                break None;
            }
            last_heartbeat = Instant::now();
        }
        match result_receiver.recv_timeout(Duration::from_millis(100)) {
            Ok(result) => finished = Some(result),
            Err(RecvTimeoutError::Disconnected) => {
                finished = Some(Err(eyre!("model preparer stopped unexpectedly")));
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    };
    if worker.join().is_err() {
        tracing::error!(model = model.id.as_str(), "model preparer panicked");
        if connected {
            let _ = write_sse(
                stream,
                &model_prepare_error("internal", "Model preparation stopped unexpectedly."),
            );
        }
        return;
    }
    let Some(result) = result else {
        return;
    };
    match result {
        Ok(()) => {
            let _ = write_sse(stream, &serde_json::json!({ "type": "ok" }));
        }
        Err(error) if canceled.load(Ordering::Acquire) => {
            tracing::debug!(%error, model = model.id.as_str(), "model preparation canceled");
            let _ = write_sse(
                stream,
                &model_prepare_error("cancelled", "Model preparation was cancelled."),
            );
        }
        Err(error) => {
            let failed_stage = crate::transcription::models::ModelPreparationStage::load(&stage);
            let code = match failed_stage {
                crate::transcription::models::ModelPreparationStage::Downloading => {
                    "download-failed"
                }
                crate::transcription::models::ModelPreparationStage::Verifying => {
                    "verification-failed"
                }
                crate::transcription::models::ModelPreparationStage::Loading => "load-failed",
            };
            tracing::error!(%error, model = model.id.as_str(), code, "model preparation failed");
            let _ = write_sse(
                stream,
                &model_prepare_error(code, "The model could not be prepared."),
            );
        }
    }
}

pub(super) fn model_prepare_error(code: &str, message: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "error",
        "error": { "code": code, "message": message },
    })
}
