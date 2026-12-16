//! The OpenCode Console card: account, device authorization, catalog
//! controls, and screenshot settings.

use rune::{El, col, row, text};

use super::super::super::controls::{self, ButtonKind, Paint};
use super::super::super::platform::Os;
use super::selection::auth_status;
use super::{
    AuthState, cancel_login, effective_caps, model_controls, open_verification, sign_in, sign_out,
    toggle_screenshot_choice,
};
use crate::app_settings::RemoteTranscriptionBackend;
use crate::console::RemoteModelApi;
use crate::desktop::i18n::tr;
use crate::rune_ui::Ui;

pub(in crate::rune_ui::picker) fn card(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let selected = crate::app_settings::remote_transcription_enabled(&ui.settings);
    let state = &ui.picker.console;
    let c = &p.k.c;
    let action = if selected {
        super::super::facts::in_use(p)
    } else {
        controls::button(
            p,
            "console-use",
            tr("Use"),
            ButtonKind::Secondary,
            |ui, _| {
                ui.update(|settings| {
                    settings.remote_transcription.backend = RemoteTranscriptionBackend::Console;
                });
            },
        )
    };
    // While Local dictates, the card is the one-line entry: naming the
    // account or catalog here would mean reading Console for a source the
    // menu is not using.
    let mut copy = col().key("console-copy").grow(1.0).shrink().gap(2.0).child(
        text("OpenCode Console")
            .key("name")
            .font(p.k.ty.body_medium)
            .color(p.text()),
    );
    if selected {
        let model = if ui.settings.remote_transcription.console.model_id.is_empty() {
            tr("Choose a model").to_owned()
        } else {
            ui.settings.remote_transcription.console.model_id.clone()
        };
        copy = copy.child(
            text(model)
                .key("summary")
                .font(controls::DESCRIPTION)
                .color(p.muted())
                .wrap(),
        );
    }
    let mut card = col()
        .key("console-card")
        .role("group")
        .label("OpenCode Console")
        .mx(24.0)
        .mt(8.0)
        .mb(12.0)
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .radius(p.k.radius.lg)
        .fill(if selected { c.layer_01 } else { c.bg_base })
        .border(p.hair, c.border_weak)
        .child(
            row()
                .key("console-heading")
                .gap(16.0)
                .center_y()
                .child(copy)
                .child(action),
        );
    if !selected {
        return card;
    }

    let status = auth_status(state);
    let mut account = row()
        .key("console-account")
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            text(status)
                .key("status")
                .font(controls::DESCRIPTION)
                .color(p.muted()),
        );
    if state.device.is_some() {
        account = account.child(controls::button_enabled(
            p,
            "console-cancel-login",
            tr("Cancel"),
            ButtonKind::Secondary,
            ui.live(),
            |ui, _| cancel_login(ui),
        ));
    } else if matches!(state.auth, AuthState::SignedIn) {
        account = account.child(controls::button_enabled(
            p,
            "console-sign-out",
            tr("Sign out"),
            ButtonKind::Secondary,
            state.busy.is_none() && ui.live(),
            |ui, _| sign_out(ui),
        ));
    } else {
        account = account.child(controls::button_enabled(
            p,
            "console-sign-in",
            tr("Sign in"),
            ButtonKind::Secondary,
            state.busy.is_none() && ui.live(),
            |ui, _| sign_in(ui),
        ));
    }
    card = card.child(account);

    if let Some(device) = &state.device {
        card = card
            .child(
                col()
                    .key("console-device")
                    .role("group")
                    .label(tr("Console device authorization"))
                    .gap(4.0)
                    .child(
                        text(tr("Enter this code in the browser:"))
                            .key("instruction")
                            .font(controls::DESCRIPTION)
                            .color(p.muted())
                            .wrap(),
                    )
                    .child(
                        text(device.user_code.clone())
                            .key("user-code")
                            .font(p.k.ty.mono)
                            .color(p.text()),
                    )
                    .child(
                        text(device.verification_url.clone())
                            .key("verification-url")
                            .font(p.k.ty.mono)
                            .color(p.muted())
                            .wrap(),
                    ),
            )
            .child(controls::button_enabled(
                p,
                "console-open-verification",
                tr("Open verification page"),
                ButtonKind::Secondary,
                ui.live(),
                |ui, _| open_verification(ui),
            ));
    }

    if matches!(state.auth, AuthState::SignedIn) {
        card = card.child(model_controls(ui, p, layer));
    }
    let caps = effective_caps(ui);
    if matches!(caps, Some((RemoteModelApi::Chat, _))) {
        card = card.child(controls::toggle_row(
            p,
            "remote-include-clipboard",
            tr("Clipboard"),
            Some(tr("Include clipboard text with each remote dictation")),
            ui.settings.remote_transcription.include_clipboard,
            |ui| {
                ui.update(|settings| {
                    settings.remote_transcription.include_clipboard =
                        !settings.remote_transcription.include_clipboard;
                });
            },
        ));
    }
    card = card.child(controls::toggle_row(
        p,
        "remote-include-hotwords",
        tr("Hotwords"),
        Some(tr(
            "Include canonical Vocabulary hotwords with each remote dictation",
        )),
        ui.settings.remote_transcription.include_hotwords,
        |ui| {
            ui.update(|settings| {
                settings.remote_transcription.include_hotwords =
                    !settings.remote_transcription.include_hotwords;
            });
        },
    ));
    if matches!(caps, Some((_, true))) {
        if ui.platform.caps.remote_screenshot {
            card = card.child(controls::toggle_row(
                p,
                "remote-include-screenshot",
                tr("Screenshot"),
                Some(tr("Include a window screenshot with each remote dictation")),
                ui.settings.remote_transcription.include_screenshot,
                |ui| {
                    toggle_screenshot_choice(ui);
                    #[cfg(all(target_os = "macos", hex_capture))]
                    if ui.settings.remote_transcription.include_screenshot {
                        // An explicit request, so macOS may register and prompt
                        // for Hex here, at most once per process.
                        request_screen_recording();
                    }
                },
            ));
            #[cfg(all(target_os = "macos", hex_capture))]
            if ui.settings.remote_transcription.include_screenshot
                && let Some(row) = screen_recording_row(ui, p)
            {
                card = card.child(row);
            }
            if ui.platform.caps.os == Os::Linux {
                card = card.child(
                    text(tr(
                        "X11, Sway 1.12+ or compatible wlroots, and KDE only; GNOME and unknown desktops are unsupported",
                    ))
                    .key("screenshot-support")
                    .font(controls::DESCRIPTION)
                    .color(p.muted())
                    .wrap(),
                );
            }
        } else {
            card = card.child(
                text(tr("Automatic screenshots are unavailable on Windows"))
                    .key("screenshot-unsupported")
                    .font(controls::DESCRIPTION)
                    .color(p.muted())
                    .wrap(),
            );
        }
    }
    if let Some(error) = &state.error {
        card = card.child(controls::note("console-error", error, p.danger()));
    }
    card
}

/// Turning Screenshot on asks macOS to register Hex for Screen Recording at
/// most once per process. It does not open the guide by itself: the state
/// row below offers Allow, Fix it, or Restart Hex, and the watched read that
/// draws it sees a grant made in System Settings within seconds.
#[cfg(all(target_os = "macos", hex_capture))]
fn request_screen_recording() {
    use crate::capture_host::ScreenAccess;
    if crate::capture_host::screen_access_watched() != ScreenAccess::Off {
        return;
    }
    // macOS can show its prompt from inside the request, so it never runs on
    // the UI thread. `quiet::request_screen_recording` binds it to once per
    // process; a thread that fails to start asks nothing.
    if std::thread::Builder::new()
        .name("hex-screen-request".into())
        .spawn(crate::screenshots::quiet::request_screen_recording)
        .is_err()
    {
        tracing::warn!("could not ask macOS to register Screen Recording");
    }
    // A grant made since the last read shows on the next one.
    crate::capture_host::invalidate_screen_access();
}

/// The Screenshot switch's Screen Recording state, through the same watched
/// read, permission control, and native guide as the rest of Settings. Off
/// offers Allow (Fix it for a stale TCC entry), a grant that needs a restart
/// offers Restart Hex, and Allowed draws nothing. The switch stays on either
/// way; a capture without the grant fails closed instead of attaching
/// something else.
#[cfg(all(target_os = "macos", hex_capture))]
fn screen_recording_row(ui: &Ui, p: Paint) -> Option<El> {
    use crate::capture_host::ScreenAccess;
    use crate::desktop::onboarding::{PermissionAction, PermissionKind};
    use crate::rune_ui::lists::{PermissionControl, permission_control};
    use crate::rune_ui::platform::PlatformRequest;

    let kind = PermissionKind::ScreenRecording;
    let access = crate::capture_host::screen_access_watched();
    let (description, control, action) = match access {
        ScreenAccess::Allowed => return None,
        ScreenAccess::NeedsRestart => (
            tr("Turns on when Hex restarts"),
            PermissionControl::Restart,
            PermissionAction::Restart,
        ),
        ScreenAccess::Off => {
            let stale = ui.platform.stale(kind);
            (
                if stale {
                    tr("An older Hex entry can keep this off")
                } else {
                    tr("Hex can't see your screen yet")
                },
                ui.platform.control_for(kind, false),
                if stale {
                    PermissionAction::ResetAndPrompt(kind)
                } else {
                    PermissionAction::ShowGuide(kind)
                },
            )
        }
    };
    Some(controls::setting_row(
        p,
        "remote-screen-recording",
        tr("Screen Recording"),
        Some(description),
        permission_control(
            p,
            "remote-screen-recording-allow",
            control,
            ButtonKind::Secondary,
            move |ui: &mut Ui| ui.ask(PlatformRequest::Permission(action)),
        ),
    ))
}
