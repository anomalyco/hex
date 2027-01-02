//! General's Speech engine row (Linux and Windows).

use rune::El;

use super::super::controls::{CardRow, Paint, icon_row};
use super::super::icons::ZAP;
use super::super::{Menu, Ui};
use super::select::quiet_select_inner;
use crate::app_settings::TranscriptionDevice;
use crate::desktop::i18n::{tr, tr_named};
use crate::transcription::SpeechBackend;

/// "Auto (GPU)" or "Auto (CPU)" while Labs › Show GPU or CPU in use is on and
/// the setting is Auto (issue 5096). `None` leaves plain "Auto": no model is
/// loaded, or its backend is neither.
fn auto_label(ui: &Ui) -> Option<String> {
    if ui.settings.transcription_device != TranscriptionDevice::Auto
        || !crate::labs::Feature::SpeechEngineDevice.on(&ui.settings)
    {
        return None;
    }
    let device = device_name(ui.view.as_ref()?.transcription.backend.as_ref()?)?;
    Some(format!("{} ({})", tr("Auto"), tr(device)))
}

fn device_name(backend: &SpeechBackend) -> Option<&'static str> {
    match backend.kind.as_str() {
        "cpu" => Some("CPU"),
        "vulkan" | "cuda" | "rocm" | "gpu" => Some("GPU"),
        _ => None,
    }
}

/// Where the speech model runs (#856): Auto, GPU or CPU, and why this
/// process runs on the CPU after a GPU failed.
pub(super) fn speech_engine_row(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> CardRow {
    let device = ui.settings.transcription_device;
    let control = quiet_select_inner(
        ui,
        p,
        Menu::Pick("speech-engine"),
        "speech-engine-control".into(),
        tr("Speech engine"),
        ["Auto", "GPU", "CPU"]
            .map(|label| tr(label).to_owned())
            .into(),
        match device {
            TranscriptionDevice::Auto => 0,
            TranscriptionDevice::Gpu => 1,
            TranscriptionDevice::Cpu => 2,
        },
        |ui, index| {
            let device = [
                TranscriptionDevice::Auto,
                TranscriptionDevice::Gpu,
                TranscriptionDevice::Cpu,
            ][index];
            // Re-picking Auto or GPU is the retry the note offers, even when
            // the setting already says GPU; the retry decides whether this
            // launch registered the CPU alone (#662).
            #[cfg(target_os = "windows")]
            if device != TranscriptionDevice::Cpu {
                crate::transcription::local_transcriber::retry_gpu_start();
            }
            if ui.settings.transcription_device != device {
                ui.update(|settings| settings.transcription_device = device);
            }
        },
        layer,
        None,
        None,
        auto_label(ui),
    );
    // Fixtures never read this machine's GPU record.
    let failed = (ui.live() && device == TranscriptionDevice::Auto)
        .then(crate::transcription::gpu_health::current)
        .flatten();
    // Without a Vulkan 1.2 driver, every choice transcribes on the CPU (#1240).
    #[cfg(target_os = "windows")]
    let vulkan_missing = crate::windows::vulkan::missing();
    #[cfg(target_os = "linux")]
    let vulkan_missing = false;
    let vulkan_note = (ui.live() && vulkan_missing).then(|| {
        tr("Hex uses the CPU because the graphics driver's Vulkan is missing or too old. Update the GPU driver to use the GPU.")
            .to_owned()
    });
    // Launched on CPU, Hex loaded no GPU driver (#1253).
    let restart_note = (ui.live() && crate::transcription::local_transcriber::gpu_after_restart())
        .then(|| tr("Turns on when Hex restarts").to_owned());
    // The last two launches crashed starting the GPU. Re-picking Auto or GPU
    // retries, even though the setting may already say GPU (#662).
    let crash_note = (ui.live()
        && device != TranscriptionDevice::Cpu
        && crate::transcription::gpu_health::crash_fallback())
    .then(|| {
        tr("Hex crashed twice starting the GPU, so speech runs on the CPU. Choose Auto or GPU to try it again.")
            .to_owned()
    });
    // This process fell back after the GPU ran out of memory (#1984). The
    // record is not saved, so it goes away when a GPU loads again or Hex
    // restarts.
    let out_of_memory_note = (ui.live() && device != TranscriptionDevice::Cpu)
        .then(crate::transcription::gpu_health::out_of_memory_fallback)
        .flatten()
        .map(|failure| {
            tr_named(
                "Hex switched to the CPU because {device} failed during transcription (out of memory). Restart Hex to use the GPU again.",
                &[("device", failure.device.as_str())],
            )
        });
    let failed_note = failed.map(|failure| {
        tr_named(
            if failure.slow {
                "Auto uses the CPU because it runs speech faster than {device}. Choose GPU to use it anyway."
            } else {
                "Auto uses the CPU because {device} stopped responding. Choose GPU to try it again."
            },
            &[("device", failure.device.as_str())],
        )
    });
    let note = vulkan_note
        .or(restart_note)
        .or(crash_note)
        .or(out_of_memory_note)
        .or(failed_note);
    icon_row(
        p,
        "speech-engine",
        // Its own icon: the wave is Speech model's, a card above.
        &ZAP,
        tr("Speech engine"),
        note.as_deref(),
        control,
    )
    .into()
}
