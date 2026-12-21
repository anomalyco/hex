//! Still and movie delivery runners.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::super::artifact::{self, ArtifactId, ArtifactKind, FileLease};
use super::super::recording::sources::{self, FINISH_FAILURE_NOTICE, MovieSourceInputs};
use super::super::{THUMB_PX, clear_save_error, record_save_error, save, sharp, shrink};
use super::types::{
    ArchiveRecord, CardEvent, DeliveryAction, DeliveryReport, DestinationChoice, LegacyRecord,
    MoviePlan, MoviePoster, MovieWrite, Preview, Runtime, StillPlacement, StillPlan,
};
use crate::app_settings::ScreenshotSettings;
use crate::capture_host::ClipPresented;
use crate::history::captures::{CaptureKind, CaptureWord};
use crate::rune_ui::screenshot_thumbnail::editor::clip::{DirectRecordingPreview, Word};
use crate::rune_ui::screenshot_thumbnail::{Recording, Taken};

struct Thumbs {
    small: (u32, u32, Vec<u8>),
    sharp: Option<(u32, u32, Vec<u8>)>,
}

fn thumbnails(image: &capture_core::Image) -> Thumbs {
    let small = shrink(image.width, image.height, &image.rgba, THUMB_PX);
    let sharp = sharp(image.width, image.height, &image.rgba);
    Thumbs { small, sharp }
}

fn preview_of(small: &(u32, u32, Vec<u8>)) -> Preview {
    Preview {
        width: small.0,
        height: small.1,
        rgba: small.2.clone(),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn timed_words(words: &[Word]) -> Vec<CaptureWord> {
    words
        .iter()
        .map(|word| CaptureWord {
            t0: word.t0,
            t1: word.t1,
            text: word.text.clone(),
        })
        .collect()
}

/// Delivers a finalized still. Must run on a worker thread (the automatic
/// Markup destination calls `editor::open_markup` directly on this thread).
pub(crate) fn deliver_still(
    runtime: &Runtime<'_>,
    image: &capture_core::Image,
    scale: f64,
    settings: &ScreenshotSettings,
    placement: StillPlacement,
) -> anyhow::Result<DeliveryReport> {
    let plan = StillPlan::from_settings(settings);
    anyhow::ensure!(plan.any_action(), "no screenshot output is enabled");
    let id = ArtifactId::generate(ArtifactKind::Still);
    let preview_needed = plan.needs_preview();
    let (bytes, thumbs) = std::thread::scope(|scope| -> anyhow::Result<_> {
        let thumb = preview_needed
            .then(|| {
                std::thread::Builder::new()
                    .name("hex-screenshot-thumb".into())
                    .spawn_scoped(scope, move || thumbnails(image))
                    .ok()
            })
            .flatten();
        let bytes = save::encode_still(image, scale, settings)?;
        let thumbs = if preview_needed {
            Some(match thumb {
                Some(handle) => handle
                    .join()
                    .map_err(|_| anyhow::anyhow!("screenshot thumbnail worker failed"))?,
                None => thumbnails(image),
            })
        } else {
            None
        };
        Ok((bytes, thumbs))
    })?;

    let extension = if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "jpg"
    } else {
        "png"
    };
    let stamp = save::Stamp::now();
    let file_name = save::still_name(&bytes, stamp);
    let folder = settings.folder();
    let mut report = DeliveryReport::new(id.clone(), ArtifactKind::Still);

    // Optional export.
    let mut export: Option<PathBuf> = None;
    if plan.save {
        report.attempt(DeliveryAction::Save);
        match save::write(&folder, &bytes) {
            Ok(path) => {
                clear_save_error();
                report.succeed(DeliveryAction::Save);
                export = Some(path);
            }
            Err(error) => {
                record_save_error(&folder, &error);
                report.fail(DeliveryAction::Save);
                tracing::warn!(
                    action = DeliveryAction::Save.id(),
                    "screenshot action failed"
                );
            }
        }
    }

    // Required private backing: only when no export exists and a requested
    // action needs a file URL or path. Bytes remain the source for Markup and
    // private history, so those never force a temporary file.
    let mut temp_lease: Option<FileLease> = None;
    let mut backing_is_temp = false;
    if export.is_none() && plan.needs_backing_after_save() {
        match runtime.temp {
            Some(temp) => match temp.write(&id, ArtifactKind::Still, &file_name, &bytes, true) {
                Ok((file, lease)) => {
                    tracing::debug!(kind = file.kind.id(), "using private screenshot temporary");
                    backing_is_temp = true;
                    temp_lease = Some(lease);
                }
                Err(_) => {
                    tracing::warn!(
                        code = "temporary_unavailable",
                        "screenshot temporary backing unavailable"
                    );
                }
            },
            None => {
                tracing::warn!(
                    code = "temporary_unavailable",
                    "screenshot temporary backing unavailable"
                );
            }
        }
    }
    let backing: Option<PathBuf> = export
        .clone()
        .or_else(|| temp_lease.as_ref().map(|lease| lease.path().to_path_buf()));

    // Private history archive, independent of the card.
    if plan.history {
        report.attempt(DeliveryAction::History);
        match thumbs.as_ref() {
            Some(thumbs) => {
                let record = ArchiveRecord {
                    id: id.clone(),
                    at_ms: now_ms(),
                    bytes: bytes.clone(),
                    extension,
                    preview: preview_of(&thumbs.small),
                };
                match runtime.history.archive_private(record) {
                    Ok(()) => report.succeed(DeliveryAction::History),
                    Err(_) => {
                        report.fail(DeliveryAction::History);
                        tracing::warn!(
                            action = DeliveryAction::History.id(),
                            "screenshot action failed"
                        );
                    }
                }
            }
            None => {
                report.fail(DeliveryAction::History);
                tracing::warn!(
                    action = DeliveryAction::History.id(),
                    "screenshot action failed"
                );
            }
        }
    }

    // Legacy history keeps indexing durable user exports only.
    if let Some(export_path) = &export
        && let Some(thumbs) = &thumbs
    {
        let _ = runtime.history.record_legacy(LegacyRecord {
            kind: CaptureKind::Shot,
            file: export_path.clone(),
            size: [image.width, image.height],
            duration_ms: 0,
            timed: Vec::new(),
            preview: preview_of(&thumbs.small),
        });
    }

    // One clipboard write. Legacy Copy only keeps image-only paste.
    if plan.copy {
        report.attempt(DeliveryAction::Copy);
        let result = if plan.legacy_copy_only {
            runtime.clipboard.copy_still(&bytes, None)
        } else {
            runtime.clipboard.copy_still(&bytes, backing.as_deref())
        };
        match result {
            Ok(()) => {
                if !plan.legacy_copy_only
                    && backing_is_temp
                    && let Some(lease) = &temp_lease
                    && let Some(temp) = runtime.temp
                {
                    let change_count = runtime.clipboard.change_count();
                    temp.hold_clipboard(lease.clone(), change_count);
                    if runtime.watch_clipboard {
                        artifact::ensure_clipboard_watcher();
                    }
                }
                report.succeed(DeliveryAction::Copy);
                if plan.legacy_copy_only {
                    runtime.presenter.notice("Copied");
                }
            }
            Err(_) => {
                report.fail(DeliveryAction::Copy);
                tracing::warn!(
                    action = DeliveryAction::Copy.id(),
                    "screenshot action failed"
                );
            }
        }
    }

    // Optional quick access.
    if plan.quick_access {
        report.attempt(DeliveryAction::QuickAccess);
        match (&backing, &thumbs) {
            (Some(path), Some(thumbs)) => {
                let taken = Taken {
                    path: path.clone(),
                    width: thumbs.small.0,
                    height: thumbs.small.1,
                    rgba: thumbs.small.2.clone(),
                    sharp: thumbs.sharp.clone(),
                    full_size: Some([image.width, image.height]),
                    scale: (scale as f32).round().max(1.0),
                    display_id: placement.display_id,
                    screen: placement.screen,
                    capture: placement.capture,
                };
                let event = CardEvent {
                    id: id.clone(),
                    kind: ArtifactKind::Still,
                    taken,
                    recording: None,
                    lease: backing_is_temp.then(|| temp_lease.clone()).flatten(),
                    sources: None,
                };
                if runtime.presenter.show_card(event) {
                    report.succeed(DeliveryAction::QuickAccess);
                } else {
                    report.fail(DeliveryAction::QuickAccess);
                    tracing::warn!(
                        action = DeliveryAction::QuickAccess.id(),
                        "screenshot action failed"
                    );
                }
            }
            (None, _) => {
                report.fail(DeliveryAction::QuickAccess);
                tracing::warn!(
                    action = DeliveryAction::QuickAccess.id(),
                    "screenshot action failed"
                );
            }
            (_, None) => {
                report.fail(DeliveryAction::QuickAccess);
                tracing::warn!(
                    action = DeliveryAction::QuickAccess.id(),
                    "screenshot action failed"
                );
            }
        }
    }

    // At most one automatic destination, plus any manual action later.
    match plan.destination {
        DestinationChoice::None => {}
        DestinationChoice::Markup => {
            report.attempt(DeliveryAction::Markup);
            match runtime.presenter.open_markup(&id, &bytes) {
                Ok(()) => report.succeed(DeliveryAction::Markup),
                Err(_) => {
                    report.fail(DeliveryAction::Markup);
                    tracing::warn!(
                        action = DeliveryAction::Markup.id(),
                        "screenshot action failed"
                    );
                }
            }
        }
        DestinationChoice::Pin => {
            report.attempt(DeliveryAction::Pin);
            match &backing {
                Some(path) => {
                    let lease = backing_is_temp.then(|| temp_lease.clone()).flatten();
                    if runtime.presenter.open_pin(&id, path.clone(), lease) {
                        report.succeed(DeliveryAction::Pin);
                    } else {
                        report.fail(DeliveryAction::Pin);
                        tracing::warn!(
                            action = DeliveryAction::Pin.id(),
                            "screenshot action failed"
                        );
                    }
                }
                None => {
                    report.fail(DeliveryAction::Pin);
                    tracing::warn!(
                        action = DeliveryAction::Pin.id(),
                        "screenshot action failed"
                    );
                }
            }
        }
    }

    report.export = export;
    report.backing = backing;
    drop(temp_lease);
    Ok(report)
}

fn direct_recording_preview(poster: &MoviePoster) -> DirectRecordingPreview {
    let (width, height, rgba) = match &poster.taken.sharp {
        Some((width, height, rgba)) => (*width, *height, rgba.clone()),
        None => (
            poster.taken.width,
            poster.taken.height,
            poster.taken.rgba.clone(),
        ),
    };
    DirectRecordingPreview {
        rgba: std::sync::Arc::from(rgba),
        width,
        height,
        movie_pixels: poster.taken.full_size.unwrap_or([width, height]),
        duration_ms: poster.duration_ms,
        has_audio: poster.audio_tracks > 0,
        scale: poster.taken.scale,
    }
}

/// Muxes once into the destination backing — the user's export when Save is
/// on, else a private temporary — then runs copy, card and editor actions
/// independently. The producer closures receive the exact backing path;
/// `poster` is called with the final backing (the export when saved, else the
/// temporary) and its failure does not block copy or editor delivery.
#[allow(dead_code, reason = "no-callback wrapper used by delivery tests")]
pub(crate) fn deliver_movie(
    runtime: &Runtime<'_>,
    plan: MoviePlan,
    folder: &Path,
    words: Vec<Word>,
    source_inputs: impl MovieSourceInputs,
    write_movie: impl FnMut(&Path) -> anyhow::Result<MovieWrite>,
    poster: impl FnOnce(&Path) -> anyhow::Result<MoviePoster>,
) -> anyhow::Result<DeliveryReport> {
    deliver_movie_presenting(
        runtime,
        plan,
        folder,
        words,
        source_inputs,
        None,
        write_movie,
        poster,
    )
}

/// [`deliver_movie`] with a completion callback fired as soon as the user's
/// card or editor is presented (or delivery finishes without one). The
/// callback receives an error when the requested UI could not be shown.
#[expect(
    clippy::too_many_arguments,
    reason = "movie delivery carries its runtime, plan, media, completion and producer closures"
)]
pub(crate) fn deliver_movie_presenting(
    runtime: &Runtime<'_>,
    plan: MoviePlan,
    folder: &Path,
    words: Vec<Word>,
    source_inputs: impl MovieSourceInputs,
    mut on_presented: Option<ClipPresented>,
    mut write_movie: impl FnMut(&Path) -> anyhow::Result<MovieWrite>,
    poster: impl FnOnce(&Path) -> anyhow::Result<MoviePoster>,
) -> anyhow::Result<DeliveryReport> {
    anyhow::ensure!(plan.any_action(), "no recording output is enabled");
    let mut movie_sources = source_inputs.into_movie_sources();
    let notify_failure = movie_sources.notify_failure;
    let id = ArtifactId::generate(ArtifactKind::Recording);
    let file_name = save::recording_name(save::Stamp::now());
    let mut report = DeliveryReport::new(id.clone(), ArtifactKind::Recording);

    // Save writes the movie directly into the export folder through a
    // hidden owner-only partial, avoiding a private temp plus full copy.
    let mut export: Option<PathBuf> = None;
    let mut write: Option<MovieWrite> = None;
    if plan.save {
        report.attempt(DeliveryAction::Save);
        match save::stage_recording(folder, &file_name, |path| write_movie(path)) {
            Ok((path, written)) => {
                clear_save_error();
                export = Some(path);
                report.succeed(DeliveryAction::Save);
                write = Some(written);
            }
            Err(error) => {
                record_save_error(folder, &error);
                report.fail(DeliveryAction::Save);
                tracing::warn!(
                    action = DeliveryAction::Save.id(),
                    "recording action failed"
                );
            }
        }
    }

    // Private temporary backing: only when Save is off or staging in the
    // export folder failed. A write failure here is the delivery's failure.
    let reserved = if write.is_none() {
        let temp = runtime
            .temp
            .ok_or_else(|| anyhow::anyhow!("no private screenshot folder is available"))
            .inspect_err(|_| notify_failure_notice(runtime, notify_failure))?;
        let reservation = temp
            .reserve(&id)
            .inspect_err(|_| notify_failure_notice(runtime, notify_failure))?;
        let temp_path = reservation
            .path(&file_name)
            .inspect_err(|_| notify_failure_notice(runtime, notify_failure))?;
        let written = write_movie(&temp_path)
            .inspect_err(|_| notify_failure_notice(runtime, notify_failure))?;
        let (temp_file, temp_lease) = reservation
            .finish(temp, ArtifactKind::Recording, &file_name)
            .inspect_err(|_| notify_failure_notice(runtime, notify_failure))?;
        write = Some(written);
        Some((temp_file, temp_lease))
    } else {
        None
    };
    let write = write.expect("movie write result");
    if write.mux_failed {
        runtime.presenter.error_tone();
        tracing::warn!(
            code = "recording_mux_failed",
            "could not mix the recording's sound in; the recording is silent"
        );
    }
    report.mux_failed = write.mux_failed;
    if let Some(audible) = &write.audible_inputs
        && !write.mux_failed
    {
        sources::retain_audible(&mut movie_sources.audio, audible);
    }

    let (temp_file, temp_lease) = match reserved {
        Some((file, lease)) => (Some(file), Some(lease)),
        None => (None, None),
    };
    let (backing_path, backing_lease, backing_is_temp) = match &export {
        Some(path) => {
            drop(temp_lease);
            (path.clone(), None, false)
        }
        None => {
            let file = temp_file.expect("temporary backing when no export");
            let lease = temp_lease.expect("temporary lease when no export");
            (file.path.clone(), Some(lease), true)
        }
    };

    // A poster is needed for a card, an open editor's direct preview, or
    // legacy history (durable export only).
    let poster = if plan.quick_access || export.is_some() || plan.open_editor {
        match poster(&backing_path) {
            Ok(poster) => Some(poster),
            Err(_) => {
                tracing::warn!(
                    code = "poster_unavailable",
                    "could not prepare the recording preview"
                );
                None
            }
        }
    } else {
        None
    };

    // Legacy history keeps indexing durable recording exports only. Only a
    // durable history receipt may link private audio retention; temp-only
    // backing, failed poster creation, and failed history creation must not
    // leave orphan private audio in the archive.
    let legacy_receipt = if let Some(export_path) = &export
        && let Some(poster) = &poster
    {
        runtime.history.record_legacy(LegacyRecord {
            kind: CaptureKind::Recording,
            file: export_path.clone(),
            size: poster
                .taken
                .full_size
                .unwrap_or([poster.taken.width, poster.taken.height]),
            duration_ms: poster.duration_ms,
            timed: timed_words(&words),
            preview: Preview {
                width: poster.taken.width,
                height: poster.taken.height,
                rgba: poster.taken.rgba.clone(),
            },
        })
    } else {
        None
    };
    report.history_recorded = legacy_receipt.is_some();

    // Raw audio and visual sources are retained only for a durable recording
    // history row, or by an independent owner-only lease for a card/editor/
    // export even when the movie backing is a durable user export. Clipboard
    // holds know only the movie lease, so they cannot extend source lifetime.
    let live_sources = plan.open_editor || (plan.quick_access && poster.is_some());
    let history_key = legacy_receipt
        .as_ref()
        .map(|receipt| receipt.history_key.as_str());
    let source_audio = movie_sources.audio.as_slice();
    let source_visuals = movie_sources.visuals.files();
    let (recording_sources, source_handoff_failed) =
        if source_audio.is_empty() && source_visuals.is_empty() {
            (None, false)
        } else {
            let preserved = if source_visuals.is_empty() {
                sources::preserve(
                    runtime.temp,
                    id.as_str(),
                    now_ms(),
                    &backing_path,
                    source_audio,
                    live_sources,
                    history_key,
                    |draft| runtime.history.archive_recording(draft),
                )
            } else {
                sources::preserve_with_visuals(
                    runtime.temp,
                    id.as_str(),
                    now_ms(),
                    &backing_path,
                    source_audio,
                    source_visuals,
                    live_sources,
                    history_key,
                    |draft| runtime.history.archive_recording(draft),
                )
            };
            (preserved.sources, preserved.failed)
        };
    report.source_handoff_failed = source_handoff_failed;

    // Present the card or editor as soon as it is ready, before clipboard
    // bookkeeping. The editor's progressive open owns the completion
    // callback until it shows its window (or drops it on failure).
    let preview = if plan.open_editor {
        poster.as_ref().map(direct_recording_preview)
    } else {
        None
    };
    let card_presented = if plan.quick_access {
        report.attempt(DeliveryAction::QuickAccess);
        match poster {
            Some(poster) => {
                let event = CardEvent {
                    id: id.clone(),
                    kind: ArtifactKind::Recording,
                    taken: poster.taken,
                    recording: Some(Recording {
                        duration_ms: poster.duration_ms,
                        bytes: poster.bytes,
                        has_audio: poster.audio_tracks > 0,
                        words: words.clone(),
                    }),
                    lease: backing_lease.clone(),
                    sources: recording_sources.clone(),
                };
                if runtime.presenter.show_card(event) {
                    report.succeed(DeliveryAction::QuickAccess);
                    Some(true)
                } else {
                    report.fail(DeliveryAction::QuickAccess);
                    tracing::warn!(
                        action = DeliveryAction::QuickAccess.id(),
                        "recording action failed"
                    );
                    Some(false)
                }
            }
            None => {
                report.fail(DeliveryAction::QuickAccess);
                tracing::warn!(
                    action = DeliveryAction::QuickAccess.id(),
                    "recording action failed"
                );
                Some(false)
            }
        }
    } else {
        None
    };

    if plan.open_editor {
        report.attempt(DeliveryAction::MovieEditor);
        let on_presented = on_presented.take();
        if runtime.presenter.open_movie_editor(
            &id,
            backing_path.clone(),
            words.clone(),
            preview,
            backing_lease.clone(),
            recording_sources.clone(),
            on_presented,
        ) {
            report.succeed(DeliveryAction::MovieEditor);
        } else {
            report.fail(DeliveryAction::MovieEditor);
            tracing::warn!(
                action = DeliveryAction::MovieEditor.id(),
                "recording action failed"
            );
        }
    } else if plan.quick_access
        && let Some(on_presented) = on_presented.take()
    {
        match card_presented {
            Some(true) => on_presented(Ok(())),
            _ => on_presented(Err("recording card failed".into())),
        }
    }

    if plan.copy {
        report.attempt(DeliveryAction::Copy);
        match runtime.clipboard.copy_file(&backing_path) {
            Ok(()) => {
                if backing_is_temp
                    && let Some(lease) = &backing_lease
                    && let Some(temp) = runtime.temp
                {
                    let change_count = runtime.clipboard.change_count();
                    temp.hold_clipboard(lease.clone(), change_count);
                    if runtime.watch_clipboard {
                        artifact::ensure_clipboard_watcher();
                    }
                }
                report.succeed(DeliveryAction::Copy);
            }
            Err(_) => {
                report.fail(DeliveryAction::Copy);
                tracing::warn!(
                    action = DeliveryAction::Copy.id(),
                    "recording action failed"
                );
            }
        }
    }

    if !plan.open_editor
        && !plan.quick_access
        && let Some(on_presented) = on_presented.take()
    {
        if report.all_failed() {
            on_presented(Err("recording was not delivered".into()));
        } else {
            on_presented(Ok(()));
        }
    }

    report.export = export;
    report.backing = Some(backing_path);
    drop(backing_lease);
    Ok(report)
}

fn notify_failure_notice(runtime: &Runtime<'_>, notify: bool) {
    if notify {
        runtime.presenter.notice(FINISH_FAILURE_NOTICE);
    }
}
