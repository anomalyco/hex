//! The Speech Model submenu's model items: one per model the runtime lists
//! (catalog downloads and imports alike), above No Downloaded Models, the
//! preparation rows, and Manage Models. The items follow the list, so an
//! import shows and takes a checkmark the way a download does (#4083).

use objc2::sel;
use objc2_foundation::{MainThreadMarker, NSString};

use super::{STATUS_ITEM, action_item};
use crate::desktop::i18n::tr_fill;
use crate::desktop::tray_menu::ModelMenuEntry;
use crate::transcription::models::TranscriptionModelId;
use crate::transcription::preparation::PreparationStatus;

/// The model a Speech Model item's tag names: its place in the list the
/// items were last built from.
pub(super) fn model_from_tag(tag: isize) -> Option<TranscriptionModelId> {
    STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let models: Vec<_> = controller
            .as_ref()?
            .model_items
            .borrow()
            .iter()
            .map(|(model, _)| *model)
            .collect();
        model_at(&models, tag)
    })
}

fn model_at(models: &[TranscriptionModelId], tag: isize) -> Option<TranscriptionModelId> {
    models.get(usize::try_from(tag).ok()?).copied()
}

/// Whether the items listing `current` must be rebuilt to list `entries`.
fn lists_differ(current: &[TranscriptionModelId], entries: &[ModelMenuEntry]) -> bool {
    !current
        .iter()
        .copied()
        .eq(entries.iter().map(|entry| entry.model))
}

pub fn update_transcription(entries: &[ModelMenuEntry], status: &PreparationStatus) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        let mut items = controller.model_items.borrow_mut();
        let current: Vec<_> = items.iter().map(|(model, _)| *model).collect();
        if lists_differ(&current, entries) {
            for (_, item) in items.drain(..) {
                controller.models_menu.removeItem(&item);
            }
            let first = controller
                .models_menu
                .indexOfItem(&controller.model_empty)
                .max(0);
            for (place, entry) in entries.iter().enumerate() {
                let item = action_item(&controller.target, &entry.title, sel!(selectModel:), mtm);
                item.setTag(place as isize);
                controller
                    .models_menu
                    .insertItem_atIndex(&item, first + place as isize);
                items.push((entry.model, item));
            }
        }
        for ((_, item), entry) in items.iter().zip(entries) {
            if item.title().to_string() != entry.title {
                item.setTitle(&NSString::from_str(&entry.title));
            }
            item.setState(if entry.selected { 1 } else { 0 });
            item.setEnabled(entry.enabled);
        }
        controller.model_empty.setHidden(!entries.is_empty());
        controller.model_preparing.setHidden(status.model.is_none());
        controller.model_cancel.setHidden(status.model.is_none());
        if let Some(model) = status.model {
            controller
                .model_preparing
                .setTitle(&NSString::from_str(&tr_fill(
                    "Preparing {}…",
                    &crate::transcription::models::definition(model).name,
                )));
        }
        controller.model_error.setHidden(status.error.is_none());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::models::CustomModelId;

    fn entry(model: TranscriptionModelId) -> ModelMenuEntry {
        ModelMenuEntry {
            model,
            title: model.as_str().into(),
            selected: false,
            enabled: true,
        }
    }

    #[test]
    fn imported_models_get_items_and_tags_like_downloads() {
        let imported = TranscriptionModelId::Custom(
            CustomModelId::parse("custom-0123456789abcdef").expect("16 hex digits"),
        );
        let catalog = TranscriptionModelId::WhisperLargeV3Turbo;
        let entries = [entry(catalog), entry(imported)];
        // An import alone, or one beside a download, rebuilds the items.
        assert!(lists_differ(&[], &entries[1..]));
        assert!(lists_differ(&[catalog], &entries));
        assert!(!lists_differ(&[catalog, imported], &entries));
        assert!(lists_differ(&[catalog, imported], &[]));
        let models = [catalog, imported];
        assert_eq!(model_at(&models, 0), Some(catalog));
        assert_eq!(model_at(&models, 1), Some(imported));
        assert_eq!(model_at(&models, 2), None);
        assert_eq!(model_at(&models, -1), None);
    }
}
