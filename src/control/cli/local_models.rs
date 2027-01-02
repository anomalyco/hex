//! `hex model import|rename|repair|remove`: run in this process on every OS,
//! against Hex's models folder and the import registry.

use std::sync::atomic::AtomicBool;

use color_eyre::eyre::{bail, eyre};

use super::stdout;
use crate::transcription::custom_models;
use crate::transcription::models::{self, CustomModelId, TranscriptionModelId};

/// `hex model import`: checks, copies, and records the file here, in this
/// process; a running Hex lists it at once.
pub(super) fn import(path: &std::path::Path, name: Option<&str>) -> color_eyre::Result<()> {
    let id = custom_models::import(path, name, &AtomicBool::new(false))?;
    let definition = custom_models::definition(id);
    Ok(stdout::line(format_args!(
        "imported\t{}\t{}",
        id.as_str(),
        definition.name
    ))?)
}

/// `hex model rename`: an import's picker name.
pub(super) fn rename(model: &str, name: &str) -> color_eyre::Result<()> {
    let id = imported(model)?;
    custom_models::rename(id, name)?;
    Ok(stdout::line(format_args!("renamed\t{}", id.as_str()))?)
}

/// `hex model repair`: rehashes Hex's copy (or a found file).
pub(super) fn repair(model: &str) -> color_eyre::Result<()> {
    let id = imported(model)?;
    custom_models::repair(id, &AtomicBool::new(false))?;
    Ok(stdout::line(format_args!("ready\t{}", id.as_str()))?)
}

/// The import or found model in use that `model` names.
fn imported(model: &str) -> color_eyre::Result<CustomModelId> {
    CustomModelId::parse(model)
        .filter(|id| custom_models::is_registered(*id))
        .ok_or_else(|| eyre!("no imported model is {model}; run `hex model list`"))
}

/// `hex model remove`: deletes a downloaded catalog model or Hex's copy of
/// an import, as the picker's Delete does (a found file is only forgotten).
/// Refuses the selected model.
pub(super) fn remove(model: &str) -> color_eyre::Result<()> {
    let id = match model.parse::<TranscriptionModelId>() {
        Ok(id) if !id.is_custom() => id,
        _ => TranscriptionModelId::Custom(imported(model)?),
    };
    let settings = crate::app_settings::AppSettings::load().unwrap_or_default();
    refuse_selected(&settings, id)?;
    let definition = models::definition(id);
    if !id.is_custom() && definition.runtime.is_gguf() {
        // A catalog file found in the Hugging Face cache counts as installed.
        let _ = crate::transcription::found_models::scan();
        let path = models::model_path(&definition)?;
        if !path.exists() && !path.with_extension("gguf.partial").exists() {
            bail!("{} is not downloaded; run `hex model list`", id.as_str());
        }
    }
    models::remove_installed(&definition)?;
    Ok(stdout::line(format_args!("removed\t{}", id.as_str()))?)
}

fn refuse_selected(
    settings: &crate::app_settings::AppSettings,
    id: TranscriptionModelId,
) -> color_eyre::Result<()> {
    if settings.transcription.model == id {
        bail!(
            "{} is the selected model; choose another with `hex model use` first",
            id.as_str()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_refuses_the_selected_catalog_model() {
        let mut settings = crate::app_settings::AppSettings::default();
        settings.transcription.model = TranscriptionModelId::FluidSpeechPro;
        let error = refuse_selected(&settings, TranscriptionModelId::FluidSpeechPro).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("fluid_speech_pro is the selected model")
        );
        refuse_selected(&settings, TranscriptionModelId::ParakeetV3).unwrap();
    }
}
