//! The same input choices as the recording toolbar, including when it is hidden.
use super::*;
use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};
use crate::audio::hex_microphone::is_hex_virtual_device_name;
use crate::desktop::onboarding::{
    PermissionAction, PermissionKind, PermissionState, permission_warnings,
};
use crate::rune_ui::{platform::PlatformRequest, settings};

const MIC: &str = "record-microphone-control";

pub(super) fn refresh(ui: &mut Ui) {
    if (ui.labs_open || ui.pane == Pane::Capture)
        && ui.live()
        && ui.is_on_screen()
        && ui.settings.screen_recording_on()
        && ui.platform.permissions.microphone == PermissionState::Ready
        && settings::microphones_outdated(ui)
    {
        settings::refresh_microphones(ui);
    }
}

fn microphone(ui: &Ui, p: Paint) -> El {
    let selected = &ui.settings.screenshots.record_microphone;
    let label = match selected.as_str() {
        RECORD_MICROPHONE_NONE => tr("None"),
        RECORD_MICROPHONE_DEFAULT => tr("Same as dictation"),
        name => name,
    };
    let control = value_button(
        p,
        MIC,
        tr("Microphone"),
        label,
        &rune_theme_opencode::icons::CHEVRON_GRABBER_VERTICAL,
        |_: &mut Ui| {},
    )
    .max_w(controls::DEVICE_SELECT_WIDTH)
    .on_press(|ui: &mut Ui, tx: &mut rune::Tx| {
        let choices = microphones(ui);
        let menu = rune::PopupMenu::picker(choices, &ui.settings.screenshots.record_microphone);
        tx.popup_menu(menu, MIC, |ui: &mut Ui, picked, _| {
            if let Some(name) = picked
                && name != ui.settings.screenshots.record_microphone
                && ui.settings.screen_recording_on()
            {
                ui.update(|settings| settings.screenshots.record_microphone = name.to_owned());
            }
        });
    });
    let control = if selected != RECORD_MICROPHONE_NONE
        && let Some(warning) = permission_warnings(ui.platform.permissions)
            .into_iter()
            .find(|w| w.kind == PermissionKind::Microphone)
    {
        let state = if warning.action == PermissionAction::Restart {
            lists::PermissionControl::Restart
        } else {
            ui.platform.control_for(warning.kind, false)
        };
        row()
            .key("controls")
            .center_y()
            .gap(12.0)
            .flex_wrap()
            .child(control)
            .child(lists::permission_control(
                p,
                "record-microphone-allow",
                state,
                ButtonKind::Secondary,
                move |ui| ui.ask(PlatformRequest::Permission(warning.action)),
            ))
    } else {
        control
    };
    setting_row(p, "record-microphone", tr("Microphone"), None, control)
}

fn microphones(ui: &Ui) -> Vec<(String, String)> {
    let mut choices: Vec<(String, String)> = vec![
        (RECORD_MICROPHONE_NONE.into(), tr("None").to_owned()),
        (
            RECORD_MICROPHONE_DEFAULT.into(),
            tr("Same as dictation").to_owned(),
        ),
    ];
    if ui.platform.permissions.microphone == PermissionState::Ready
        && let Ok(devices) = &ui.microphones
    {
        for name in &devices.names {
            if !is_hex_virtual_device_name(name) && !choices.iter().any(|(id, _)| id == name) {
                choices.push((name.clone(), name.clone()));
            }
        }
    }
    // Keep a saved, unplugged input visible until the user changes it.
    let saved = &ui.settings.screenshots.record_microphone;
    if !is_hex_virtual_device_name(saved) && !choices.iter().any(|(id, _)| id == saved) {
        let label = if ui.platform.permissions.microphone == PermissionState::Ready
            && ui.microphones.is_ok()
        {
            crate::desktop::i18n::tr_fill("{} (not connected)", saved)
        } else {
            saved.clone()
        };
        choices.push((saved.clone(), label));
    }
    choices
}

pub(super) fn rows(ui: &Ui, p: Paint) -> Vec<El> {
    let s = &ui.settings.screenshots;
    let mut rows = vec![microphone(ui, p)];
    // The user can always turn an input off. Only an explicit Allow requests access.
    rows.push(toggle_row(
        p,
        "record-system-audio",
        tr("Record computer audio"),
        None,
        s.record_system_audio,
        |ui| {
            ui.update(|settings| settings.screenshots.record_system_audio ^= true);
        },
    ));
    if s.record_system_audio && !ui.platform.system_audio {
        let kind = PermissionKind::SystemAudio;
        rows.push(setting_row(
            p,
            "record-audio-permission",
            tr("Screen & System Audio Recording"),
            None,
            lists::permission_control(
                p,
                "record-audio-allow",
                ui.platform.control_for(kind, false),
                ButtonKind::Secondary,
                move |ui| {
                    ui.ask(if ui.platform.stale(kind) {
                        PlatformRequest::Permission(PermissionAction::ResetAndPrompt(kind))
                    } else {
                        PlatformRequest::SystemAudio
                    });
                },
            ),
        ));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_settings::ScreenshotToolbar;
    use crate::rune_ui::platform::PlatformHost;

    fn recording() -> rune::Runtime<Ui> {
        let mut rt = screenshots_pane_runtime();
        rt.update(|ui, _| {
            ui.settings.capture.enabled = false;
            ui.settings.labs.screenshots = false;
            ui.settings.labs.screen_recording = true;
            ui.settings.screenshots.toolbar_position = ScreenshotToolbar::None;
            ui.microphones = Ok(crate::audio::InputDevices {
                names: vec!["Studio input".into(), "Hex Microphone".into()],
                ..Default::default()
            });
        });
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        rt
    }

    #[test]
    fn recording_audio_works_with_the_toolbar_hidden() {
        let mut rt = recording();
        assert!(rt.find("matrix-rec-save").is_some());
        assert!(rt.find("screenshot-corner").is_some());
        assert!(crate::rune_ui::labs::recording::terms(String::new(), true).contains("clipboard"));
        assert!(
            !microphones(&rt.state)
                .iter()
                .any(|(id, _)| id == "Hex Microphone")
        );
        pick(&mut rt, MIC, "Studio input");
        assert_eq!(
            rt.state.settings.screenshots.record_microphone,
            "Studio input"
        );
        rt.update(|ui, _| ui.microphones = Ok(Default::default()));
        assert!(
            microphones(&rt.state)
                .iter()
                .any(|(id, _)| id == "Studio input")
        );
        pick(&mut rt, MIC, RECORD_MICROPHONE_NONE);
        assert_eq!(
            rt.state.settings.screenshots.record_microphone,
            RECORD_MICROPHONE_NONE
        );
        tap(&mut rt, "record-system-audio");
        assert!(rt.state.settings.screenshots.record_system_audio);
        pick(&mut rt, MIC, RECORD_MICROPHONE_DEFAULT);
        let s = &rt.state.settings.screenshots;
        assert_eq!(s.record_microphone, RECORD_MICROPHONE_DEFAULT);
        assert_eq!(s.toolbar_position, ScreenshotToolbar::None);
        assert!(s.record_system_audio);
    }

    #[test]
    fn stable_recording_keeps_audio_and_folder_but_hides_dev_outputs() {
        let _stable = crate::dev_build::pretend_stable();
        let mut rt = recording();
        rt.update(|ui, _| {
            let s = &mut ui.settings.screenshots;
            s.record_save_file = false;
            s.record_copy_file = true;
            s.record_open_editor = true;
        });
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        for key in [
            "after-recording",
            "matrix-rec-save",
            "matrix-rec-copy",
            "matrix-rec-quick-access",
            "matrix-rec-editor",
            "screenshot-corner",
        ] {
            assert!(rt.find(key).is_none(), "{key}");
        }
        assert!(rt.find("choose-screenshot-folder").is_some());
        assert!(!crate::rune_ui::labs::recording::terms(String::new(), true).contains("clipboard"));
        pick(&mut rt, MIC, RECORD_MICROPHONE_NONE);
        tap(&mut rt, "record-system-audio");
        let s = &rt.state.settings.screenshots;
        assert_eq!(s.record_microphone, RECORD_MICROPHONE_NONE);
        assert!(s.record_system_audio);
        assert!(!s.record_save_file && s.record_copy_file && s.record_open_editor);
        assert!(s.for_still().record_save_file);
    }

    #[test]
    fn recording_permissions_are_requested_only_from_allow() {
        let mut rt = recording();
        rt.update(|ui, _| {
            ui.platform.permissions.microphone = PermissionState::NeedsRequest;
            ui.platform.system_audio = false;
        });
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        assert!(rt.find("record-audio-allow").is_none());
        tap(&mut rt, "record-system-audio");
        assert!(!rt.state.platform.asked(PermissionKind::SystemAudio));
        assert!(!rt.state.platform.asked(PermissionKind::Microphone));
        tap(&mut rt, "record-microphone-allow");
        tap(&mut rt, "record-audio-allow");
        let PlatformHost::Fixture(requests) = &rt.state.host else {
            panic!("fixture host")
        };
        assert!(requests.contains(&PlatformRequest::Permission(
            PermissionAction::RequestMicrophone
        )));
        assert!(requests.contains(&PlatformRequest::SystemAudio));
        tap(&mut rt, "record-system-audio");
        assert!(rt.find("record-audio-allow").is_none());
        pick(&mut rt, MIC, RECORD_MICROPHONE_NONE);
        assert!(rt.find("record-microphone-allow").is_none());
    }
}
