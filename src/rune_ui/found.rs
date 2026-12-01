//! Models found on this computer, in the window: the hub-cache scan the
//! picker and onboarding's model step start when they open (never in the
//! background), and choosing a found file that isn't a catalog model, which
//! hashes it once on a worker and registers it in place before preparing it.

use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rune::Waker;

use super::{Request, Ui};
use crate::transcription::custom_models;
use crate::transcription::found_models::{self, Found};
use crate::transcription::models::{CustomModelId, TranscriptionModelId, TranscriptionSelection};

#[derive(Default)]
pub(super) struct FoundState {
    /// The last hub-cache scan's compatible models this build can run, which
    /// the picker and onboarding start when they open.
    pub(super) models: Vec<Found>,
    /// The model onboarding's choice asked for, which the next model
    /// download prepares instead of the saved selection.
    pub(super) choice: Option<TranscriptionSelection>,
    scan: Option<Receiver<Vec<Found>>>,
    /// Hashing and registering a chosen file; true when onboarding chose it.
    adopting: Option<(Receiver<Result<CustomModelId, String>>, bool)>,
    pub(super) error: Option<String>,
    /// Whether this window has scanned since it opened the picker or step.
    scanned: bool,
    /// The onboarding list's row the person picked, which started; until
    /// then the recommended model's row is selected.
    pub(super) picked: Option<usize>,
    /// The recommended model when the list first showed (`found_choice`).
    pub(super) recommended: Option<TranscriptionSelection>,
}

impl FoundState {
    pub(super) fn adopting(&self) -> bool {
        self.adopting.is_some()
    }

    pub(super) fn scanning(&self) -> bool {
        self.scan.is_some()
    }
}

fn wake(waker: Option<Waker>) -> impl Fn() + Send + 'static {
    move || {
        if let Some(waker) = &waker {
            waker();
        }
    }
}

/// Starts a scan when the picker or onboarding's model step opens. Headers
/// only, and an unchanged file is answered from the cache.
pub(super) fn scan(ui: &mut Ui) {
    if !ui.live() || ui.found.scan.is_some() {
        return;
    }
    ui.found.scanned = true;
    let (sender, receiver) = channel();
    let wake = wake(ui.modes.waker.clone());
    let started = std::thread::Builder::new()
        .name("hex-found-models".into())
        .spawn(move || {
            let _ = sender.send(found_models::scan());
            wake();
        });
    if started.is_ok() {
        ui.found.scan = Some(receiver);
    }
}

/// Starts a scan the first time onboarding shows.
pub(super) fn scan_for_setup(ui: &mut Ui) {
    if !ui.found.scanned {
        scan(ui);
    }
}

/// Whether this build can run `found`: a file naming a catalog model must
/// name one the catalog offers here (Parakeet Ultra with its Labs switch off
/// does not), while a file Hex hasn't tested has no catalog entry to check.
fn usable(found: &Found) -> bool {
    found
        .catalog
        .is_none_or(|id| crate::transcription::models::definition(id).available())
}

/// The scan's answer without the files this build can't run, so the model
/// step, the picker's found section, and the download they hold all agree.
pub(super) fn keep_usable(models: Vec<Found>) -> Vec<Found> {
    models.into_iter().filter(usable).collect()
}

/// The scan's and the chosen file's results; true when they changed what shows.
pub(super) fn poll(ui: &mut Ui) -> bool {
    let mut changed = false;
    match ui.found.scan.as_ref().map(Receiver::try_recv) {
        Some(Ok(found)) => {
            ui.found.scan = None;
            ui.found.models = keep_usable(found);
            changed = true;
        }
        Some(Err(TryRecvError::Disconnected)) => ui.found.scan = None,
        _ => {}
    }
    let adopted = match ui
        .found
        .adopting
        .as_ref()
        .map(|(receiver, _)| receiver.try_recv())
    {
        Some(Ok(result)) => Some(result),
        Some(Err(TryRecvError::Disconnected)) => Some(Err(crate::desktop::i18n::tr(
            "Checking the model stopped.",
        )
        .into())),
        _ => None,
    };
    if let Some(result) = adopted {
        let onboarding = ui
            .found
            .adopting
            .take()
            .is_some_and(|(_, onboarding)| onboarding);
        changed = true;
        match result {
            Ok(id) => {
                let model = TranscriptionModelId::Custom(id);
                let target = if onboarding {
                    ui.settings.transcription.language.as_str()
                } else {
                    super::picker::language(ui)
                };
                let language = crate::transcription::models::definition(model)
                    .language_for(target)
                    .to_owned();
                if onboarding {
                    super::found_choice::prepare(ui, TranscriptionSelection { model, language });
                } else {
                    ui.send(Request::ChooseModel { model, language });
                }
            }
            Err(error) => {
                ui.found.error = Some(error);
                if onboarding {
                    ui.found.picked = None;
                }
            }
        }
    }
    changed
}

/// Uses `found`, a file that isn't a catalog model, where it is: its full
/// SHA-256 once on a worker (it must match the hub's blob name), then the
/// model is prepared, and its load is the final test.
pub(super) fn adopt(ui: &mut Ui, found: Found, onboarding: bool) {
    if !ui.live() || ui.found.adopting.is_some() {
        return;
    }
    ui.found.error = None;
    let (sender, receiver) = channel();
    let wake = wake(ui.modes.waker.clone());
    let started = std::thread::Builder::new()
        .name("hex-found-adopt".into())
        .spawn(move || {
            let result = custom_models::adopt_in_place(
                &found.path,
                found.blob_sha256.as_deref(),
                &found.source(),
                &AtomicBool::new(false),
            )
            .map_err(|error| format!("{error:#}"));
            let _ = sender.send(result);
            wake();
        });
    match started {
        Ok(_) => ui.found.adopting = Some((receiver, onboarding)),
        Err(error) => ui.found.error = Some(error.to_string()),
    }
}

/// Two found files for scenes: Parakeet v3's pinned file (an exact catalog
/// match) and a Whisper Small Q8_0 Hex hasn't tested.
pub(super) fn fixture() -> Vec<Found> {
    let hub = std::path::Path::new("/home/you/.cache/huggingface/hub");
    vec![
        fixture_catalog(TranscriptionModelId::ParakeetV3),
        Found {
            path: hub.join(
                "models--handy-computer--whisper-small-gguf/snapshots/3b8e0c4f9d2a7e61c5f0a9b8d7c6e5f4a3b2c1d0/whisper-small-Q8_0.gguf",
            ),
            repository: "handy-computer/whisper-small-gguf".into(),
            revision: "3b8e0c4f9d2a7e61c5f0a9b8d7c6e5f4a3b2c1d0".into(),
            file_name: "whisper-small-Q8_0.gguf".into(),
            bytes: 264_000_000,
            blob_sha256: Some("9f".repeat(32)),
            catalog: None,
            name: "Whisper Small".into(),
            architecture: "whisper".into(),
            variant: "whisper-small".into(),
            languages: vec!["en".into(), "de".into(), "fr".into()],
            compression: "Q8_0",
            tensor_bytes: 262_000_000,
            too_big: false,
        },
    ]
}

/// The picker's "Found on this computer" section: compatible files that
/// aren't catalog models and aren't in use yet, each labelled from its
/// header and path, marked untested, with Use.
pub(super) fn section(ui: &Ui, p: super::controls::Paint) -> Option<rune::El> {
    use rune::{col, row, text};
    use rune_kit::Badge;
    let found: Vec<(usize, &Found)> = ui
        .found
        .models
        .iter()
        .enumerate()
        .filter(|(_, found)| found.catalog.is_none() && !custom_models::uses_path(&found.path))
        .collect();
    if found.is_empty() {
        return None;
    }
    let c = &p.k.c;
    let mut section = col().key("found-models").gap(8.0).child(
        text(crate::desktop::i18n::tr("Found on this computer"))
            .key("found-heading")
            .font(p.k.ty.small_medium)
            .color(p.faint())
            .pt(4.0),
    );
    for (index, model) in found {
        let detail = format!(
            "{} · {} · {}",
            model.compression,
            model.source(),
            crate::desktop::i18n::tr_fill("{} languages", &model.languages.len().to_string())
        );
        let use_button = super::controls::button(
            p,
            "use-found",
            if ui.found.adopting() {
                crate::desktop::i18n::tr("Checking…")
            } else {
                crate::desktop::i18n::tr("Use")
            },
            super::controls::ButtonKind::Secondary,
            move |ui: &mut Ui, _| {
                if let Some(found) = ui.found.models.get(index).cloned() {
                    adopt(ui, found, false);
                }
            },
        );
        let mut card = col()
            .key(format!("found{index}"))
            .px(16.0)
            .py(12.0)
            .gap(6.0)
            .radius(p.k.radius.lg)
            .fill(c.bg_base)
            .border(p.hair, c.border_weak)
            .child(
                row()
                    .key("top")
                    .gap(12.0)
                    .center_y()
                    .child(
                        row()
                            .key("title")
                            .gap(8.0)
                            .center_y()
                            .grow(1.0)
                            .shrink()
                            .child(
                                text(model.name.clone())
                                    .key("name")
                                    .font(p.k.ty.body_medium)
                                    .color(p.text()),
                            )
                            .child(
                                Badge::new(crate::desktop::i18n::tr("Not tested by Hex"))
                                    .build(p.k),
                            ),
                    )
                    .child(use_button),
            )
            .child(
                text(detail)
                    .key("metadata")
                    .font(p.k.ty.small)
                    .color(p.muted())
                    .wrap(),
            );
        if model.too_big {
            card = card.child(
                text(crate::desktop::i18n::tr(
                    "It may be too big for this computer's GPU memory.",
                ))
                .key("too-big")
                .font(p.k.ty.small)
                .color(p.warning())
                .wrap(),
            );
        }
        section = section.child(card);
    }
    Some(
        section.child(
            text(crate::desktop::i18n::tr(
                "Compatible doesn't mean accurate: a model that loads can still transcribe poorly.",
            ))
            .key("found-note")
            .font(p.k.ty.small)
            .color(p.muted())
            .wrap(),
        ),
    )
}

/// `model`'s pinned file, as a scene's hub cache holds it.
pub(super) fn fixture_catalog(model: TranscriptionModelId) -> Found {
    let definition = crate::transcription::models::definition(model);
    let crate::transcription::models::ModelRuntime::Gguf(artifact) = &definition.runtime else {
        unreachable!("scenes use GGUF models");
    };
    let folder = format!("models--{}", artifact.repository.replacen('/', "--", 1));
    Found {
        path: std::path::Path::new("/home/you/.cache/huggingface/hub")
            .join(folder)
            .join("snapshots")
            .join(artifact.revision)
            .join(artifact.filename.as_ref()),
        repository: artifact.repository.into(),
        revision: artifact.revision.into(),
        file_name: artifact.filename.to_string(),
        bytes: artifact.bytes,
        blob_sha256: Some(artifact.sha256.to_string()),
        catalog: Some(model),
        name: definition.name.to_string(),
        architecture: artifact.architecture.into(),
        variant: artifact.variant.to_string(),
        languages: definition
            .languages
            .iter()
            .map(|code| (*code).to_owned())
            .collect(),
        compression: "Q8_0",
        tensor_bytes: artifact.bytes,
        too_big: false,
    }
}

/// Onboarding's model step over [`fixture`]: with the recommended model's
/// exact file too, or with the recommended model picked and downloading.
fn onboarding_scene(ui: &mut Ui, recommended_found: bool, downloading: bool) {
    *ui = super::portal_fixture();
    ui.found.models = fixture();
    if recommended_found {
        let recommended = fixture_catalog(ui.settings.transcription.model);
        ui.found.models.insert(0, recommended);
    }
    super::onboarding::fixture(ui, crate::desktop::onboarding::Step::Setup, false);
    if downloading {
        super::found_choice::start_selected(ui);
        super::onboarding::set_downloaded(ui, 42);
        super::onboarding::poll(ui);
    }
    super::onboarding_kit::live::fixture(ui, super::Page::Download);
}

/// The list as it opens.
pub(super) fn listed(ui: &mut Ui) {
    onboarding_scene(ui, false, false);
}

/// The recommended model picked and downloading.
pub(super) fn loading(ui: &mut Ui) {
    onboarding_scene(ui, false, true);
}

/// The recommended model's exact file found too.
pub(super) fn present(ui: &mut Ui) {
    onboarding_scene(ui, true, false);
}

/// Continued from the list with ours downloading: the next page, with Back
/// to the list.
pub(super) fn chosen(ui: &mut Ui) {
    onboarding_scene(ui, false, true);
    super::onboarding_kit::live::continue_model(ui);
    super::onboarding_kit::live::fixture_resume(ui, super::Page::Demo);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// The scan's answer is filtered as it arrives, so a file naming a model
    /// this build can't run (an import that isn't here, as a Labs-off
    /// Parakeet Ultra is) never reaches the model step, while a usable one
    /// still does.
    #[test]
    fn a_scan_keeps_only_the_models_this_build_can_run() {
        let models = std::env::temp_dir().join(format!("hex-found-poll-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&models);
        std::fs::create_dir_all(&models).unwrap();
        crate::transcription::models::set_test_models_dir(Some(models.clone()));

        let mut unavailable = fixture_catalog(TranscriptionModelId::ParakeetV3);
        unavailable.catalog = Some(TranscriptionModelId::Custom(
            CustomModelId::parse("custom-0123456789abcdef").expect("a custom id"),
        ));
        let mut ui = crate::rune_ui::Ui::with(
            crate::app_settings::AppSettings::default(),
            crate::rune_ui::Service::Fixture(Vec::new()),
        );
        let (sender, receiver) = channel();
        sender
            .send(vec![
                unavailable,
                fixture_catalog(TranscriptionModelId::ParakeetV3),
            ])
            .unwrap();
        ui.found.scan = Some(receiver);

        assert!(poll(&mut ui), "the scan's answer changed what shows");
        assert_eq!(
            ui.found
                .models
                .iter()
                .map(|found| found.catalog)
                .collect::<Vec<_>>(),
            vec![Some(TranscriptionModelId::ParakeetV3)],
            "only the model this build offers is kept"
        );

        crate::transcription::models::set_test_models_dir(None);
        std::fs::remove_dir_all(models).unwrap();
    }
}
