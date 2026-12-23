//! Scenes' Labs fixtures: labs turned on the way the Labs and General
//! scenes show them.

use super::*;

pub(super) fn settings_window(ui: &mut Ui) {
    *ui = mac_fixture();
    ui.settings.labs.new_settings_window = true;
    crate::labs::apply(&ui.settings.labs);
}

/// A saved model switch alongside the default dictation and paste shortcuts.
/// Escape occurs in several contexts, so filtering still shows group headings.
pub(super) fn shortcuts(ui: &mut Ui, query: &str) {
    *ui = mac_fixture();
    let settings = &mut ui.settings;
    settings.experimental.hex_microphone = false;
    settings.labs.new_settings_window = true;
    settings.labs.keyboard_shortcuts = true;
    settings.labs.caps_lock_dictation = true;
    settings.labs.cancel_any_mode = true;
    settings.labs.meeting_shortcut = true;
    settings.labs.model_switch_shortcut = true;
    settings.meetings.hotkey = None;
    settings.raw_dictation_hotkey = None;
    shortcut_mode::Trigger::HoldOrDoubleTap.apply(settings);
    #[cfg(target_os = "macos")]
    {
        settings.dictation_hotkey = HotkeyBinding {
            modifiers: HotkeyModifiers::option(),
            key: None,
        };
    }
    let other = TranscriptionModelId::WhisperLargeV3Turbo;
    settings.model_switch_other = Some(crate::app_settings::KeyboardModelChoice {
        model: other,
        language: "en".into(),
    });
    ui.picker.installed = Some(vec![settings.transcription.model, other]);
    settings.model_switch_hotkey = Some(HotkeyBinding {
        modifiers: HotkeyModifiers {
            shift: Some(ModifierSide::Either),
            ..HotkeyModifiers::option()
        },
        key: Some(HotkeyKey {
            code: 46,
            label: "M".into(),
        }),
    });
    #[cfg(hex_capture)]
    {
        settings.capture.enabled = true;
        ui.platform.scrawl = Some(platform::ScrawlView::preview());
    }
    crate::labs::apply(&settings.labs);
    if Pane::Shortcuts.shown(ui) {
        ui.pane = Pane::Shortcuts;
        ui.shortcuts.replace_text(query);
    }
}

pub(super) fn settings_current(ui: &mut Ui) {
    settings_window(ui);
    ui.update_asked = true;
}

pub(super) fn settings_ready(ui: &mut Ui) {
    settings_window(ui);
    if let Some(view) = &mut ui.view {
        view.update_status = DesktopUpdateStatus::ReadyToRestart;
    }
}

/// Labs with a few labs on: every store scene's fixture, so a lab reads
/// the same in each.
pub(super) fn backup_microphone_lab(ui: &mut Ui) {
    labs_with_some_on(ui);
    ui.settings.labs.backup_microphone = true;
    ui.settings.labs.backup_microphone_device = Some("RODE NT-USB".into());
    ui.settings.microphone = Some("Wireless Mic Rx".into());
    ui.microphones = Ok(crate::audio::InputDevices {
        names: vec![
            "MacBook Pro Microphone".into(),
            "RODE NT-USB".into(),
            "Wireless Mic Rx".into(),
        ],
        system_default: Some("MacBook Pro Microphone".into()),
        ..Default::default()
    });
    ui.lab_store.search = rune::TextEdit::new("Backup".to_owned());
}

pub(super) fn labs_with_some_on(ui: &mut Ui) {
    *ui = mac_fixture();
    for feature in [
        crate::labs::Feature::LiveText,
        crate::labs::Feature::SmartSpacing,
        crate::labs::Feature::TapOrHold,
    ] {
        feature.set(&mut ui.settings, true);
    }
    #[cfg(hex_capture)]
    {
        ui.platform.scrawl = Some(platform::ScrawlView::preview());
    }
    ui.labs_open = true;
}

/// General with Labs › Only my languages on, `model` on Auto, and English
/// and Spanish chosen.
pub(super) fn auto_languages(ui: &mut Ui, model: TranscriptionModelId) {
    *ui = portal_fixture();
    ui.settings.labs.only_my_languages = true;
    ui.settings.labs.auto_languages = vec!["en".into(), "es".into()];
    ui.settings.transcription = crate::transcription::models::TranscriptionSelection {
        model,
        language: crate::transcription::models::AUTO_LANGUAGE.into(),
    };
    ui.picker.installed = Some(vec![model]);
}
