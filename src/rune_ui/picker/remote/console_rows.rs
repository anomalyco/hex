//! The Console tab's UI rows: account and balance, device authorization,
//! and the model catalog controls.

use rune::{El, row, text};

use crate::app_settings::{RemoteTranscriptionBackend, backend_allowed_under};
use crate::console::{DeviceAuthorization, RemoteModelApi};
use crate::desktop::i18n::tr;
use crate::policy::Policy;

use super::super::super::Ui;
use super::super::super::controls::{self, Paint};
use super::card;
use super::console::{
    AuthState, BalanceState, Busy, State, cancel_login, open_verification, refresh_models, sign_in,
    sign_out,
};
use super::model_rows;
use super::selection::ModelSlot;

/// What the selected Console card must read now. `None` once the card is
/// settled, so a signed-in card with its catalog and balance schedules no
/// further frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Due {
    Session,
    Catalog,
}

pub(super) fn due(state: &State) -> Option<Due> {
    if state.busy.is_some() || state.events.is_some() {
        return None;
    }
    match state.auth {
        AuthState::Unknown => Some(Due::Session),
        AuthState::SignedIn
            if !state.models_loaded || matches!(state.balance, BalanceState::Unknown) =>
        {
            Some(Due::Catalog)
        }
        AuthState::SignedIn | AuthState::SignedOut => None,
    }
}

pub(super) fn auth_status(state: &State) -> &'static str {
    match (&state.auth, state.busy) {
        (_, Some(Busy::Status)) => tr("Checking…"),
        (_, Some(Busy::Login)) => tr("Signing in…"),
        (_, Some(Busy::Catalog)) => tr("Loading models…"),
        (_, Some(Busy::Refresh)) => tr("Refreshing…"),
        (_, Some(Busy::Logout)) => tr("Signing out…"),
        (AuthState::Unknown, None) => tr("Checking…"),
        (AuthState::SignedOut, None) => tr("Signed out"),
        (AuthState::SignedIn, None) => tr("Signed in"),
    }
}

/// The selected Console model's API and image capability: the loaded catalog
/// entry when present, otherwise the persisted Console choice. No selected
/// model means Screenshot does not apply.
pub(super) fn effective_caps(ui: &Ui) -> Option<(RemoteModelApi, bool)> {
    let saved = &ui.settings.remote_transcription.console;
    if saved.model_id.is_empty() {
        return None;
    }
    if let Some(model) = ui
        .picker
        .remote
        .console
        .models
        .iter()
        .find(|model| model.matches(&saved.provider_key, &saved.model_id))
    {
        return Some((model.api, model.image_input));
    }
    Some((saved.api, saved.effective_image_input()))
}

/// The muted balance line inside `console-account`'s subtitle.
fn balance_subtitle(ui: &Ui, p: Paint) -> El {
    let state = &ui.picker.remote.console;
    let (value, note) = match &state.balance {
        BalanceState::Loaded(balance) => {
            let note = if balance.overdue {
                Some((tr("Overdue"), p.danger()))
            } else if balance.is_credit_mode() {
                Some((tr("Credit"), p.muted()))
            } else if balance.auto_recharge_enabled {
                Some((tr("Auto-recharge on"), p.muted()))
            } else {
                None
            };
            let value = balance.formatted_balance().unwrap_or_else(|| {
                if balance.funded {
                    tr("Funded").to_owned()
                } else {
                    tr("Not funded").to_owned()
                }
            });
            (value, note)
        }
        BalanceState::Failed => (tr("Unavailable").to_owned(), None),
        BalanceState::Unknown => (tr("Checking…").to_owned(), None),
    };
    let mut line = row()
        .key("console-balance")
        .gap(4.0)
        .center_y()
        .flex_wrap()
        .min_w(0.0)
        .child(
            text(tr("Balance"))
                .key("console-balance-label")
                .font(controls::DESCRIPTION)
                .color(p.muted()),
        )
        .child(
            text(value)
                .key("console-balance-value")
                .font(p.tabular(controls::DESCRIPTION))
                .color(p.muted()),
        );
    if let Some((copy, color)) = note {
        line = line
            .child(text("·").font(controls::DESCRIPTION).color(p.muted()))
            .child(
                text(copy)
                    .key("console-balance-note")
                    .font(controls::DESCRIPTION)
                    .color(color),
            );
    }
    line
}

pub(super) fn rows(
    ui: &Ui,
    p: Paint,
    max_trigger: f32,
    max_menu: f32,
    layer: &mut Vec<El>,
) -> Vec<El> {
    if !backend_allowed_under(RemoteTranscriptionBackend::Console, Policy::current()) {
        return vec![card::locked_note(p, "console-locked")];
    }
    let state = &ui.picker.remote.console;
    let signed_in = matches!(state.auth, AuthState::SignedIn);
    let busy_ok = state.busy.is_none() && ui.live();
    let mut rows: Vec<El> = Vec::new();
    let mut actions = row()
        .key("console-account-actions")
        .gap(8.0)
        .center_y()
        .flex_wrap();
    if state.device.is_some() {
        actions = actions.child(card::row_button_enabled(
            p,
            "console-cancel-login",
            tr("Cancel"),
            controls::ButtonKind::Secondary,
            ui.live(),
            |ui, _| cancel_login(ui),
        ));
    } else if signed_in {
        actions = actions
            .child(card::row_button_enabled(
                p,
                "console-refresh-models",
                tr("Refresh"),
                controls::ButtonKind::Secondary,
                busy_ok,
                |ui, _| refresh_models(ui),
            ))
            .child(card::row_button_enabled(
                p,
                "console-sign-out",
                tr("Sign out"),
                controls::ButtonKind::Secondary,
                busy_ok,
                |ui, _| sign_out(ui),
            ));
    } else {
        actions = actions.child(card::row_button_enabled(
            p,
            "console-sign-in",
            tr("Sign in"),
            controls::ButtonKind::Secondary,
            busy_ok,
            |ui, _| sign_in(ui),
        ));
    }
    let extra = if state.busy.is_some() || matches!(state.auth, AuthState::Unknown) {
        vec![
            text(auth_status(state).to_owned())
                .key("status")
                .font(controls::DESCRIPTION)
                .color(p.muted())
                .shrink()
                .min_w(0.0)
                .wrap(),
        ]
    } else if signed_in {
        vec![balance_subtitle(ui, p)]
    } else {
        Vec::new()
    };
    rows.push(card::remote_row_extra(
        p,
        "console-account",
        tr("Account"),
        extra,
        actions,
    ));
    if let Some(device) = &state.device {
        rows.push(device_block(p, device));
    }
    if signed_in {
        rows.extend(model_controls(ui, p, max_trigger, max_menu, layer));
    }
    if let Some(error) = &state.error {
        rows.push(
            row()
                .key("console-error-row")
                .px(controls::METRICS.row_px)
                .py(10.0)
                .min_w(0.0)
                .child(
                    controls::note("console-error", error, p.danger())
                        .grow(1.0)
                        .min_w(0.0),
                ),
        );
    }
    rows
}

fn device_block(p: Paint, device: &DeviceAuthorization) -> El {
    row()
        .key("console-device-row")
        .px(controls::METRICS.row_px)
        .py(10.0)
        .min_w(0.0)
        .child(
            rune::col()
                .key("console-device")
                .role("group")
                .label(tr("Console device authorization"))
                .grow(1.0)
                .min_w(0.0)
                .gap(10.0)
                .child(
                    rune::col()
                        .key("console-device-copy")
                        .gap(4.0)
                        .min_w(0.0)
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
                .child(row().key("console-device-actions").min_w(0.0).child(
                    card::row_button_enabled(
                        p,
                        "console-open-verification",
                        tr("Open verification page"),
                        controls::ButtonKind::Secondary,
                        true,
                        |ui, _| open_verification(ui),
                    ),
                )),
        )
}

fn model_controls(
    ui: &Ui,
    p: Paint,
    max_trigger: f32,
    max_menu: f32,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let state = &ui.picker.remote.console;
    if super::selection::providers(&state.models).is_empty() {
        if state.models_loaded && state.busy.is_none() && state.error.is_none() {
            return vec![model_rows::empty_row(
                p,
                "console-empty",
                tr("No compatible Console models are available"),
            )];
        }
        return Vec::new();
    }
    model_rows::controls(ui, p, ModelSlot::Console, max_trigger, max_menu, layer)
}
