//! Remote Dictation's card state: Console, OpenCode (Local or Remote), and
//! Custom API backends share one card with a three-way tab bar, each with its
//! own state and lazy catalog worker.

use rune::{El, Tx, col, row, text};
use rune_kit::{ControlSize, IconButton, IconButtonVariant};

use super::Ui;
use crate::app_settings::{
    RemoteTranscriptionBackend, remote_annotate_enabled, remote_dictation_available,
    remote_transcription_enabled,
};
use crate::console::RemoteModelApi;
use crate::desktop::i18n::tr;
use crate::rune_ui::{Menu, Modal, controls};

pub(super) mod card;
pub(in crate::rune_ui) mod console;
mod console_rows;
pub(in crate::rune_ui) mod custom;
mod custom_fields;
mod model_rows;
pub(in crate::rune_ui) mod opencode;
pub(in crate::rune_ui) mod opencode_remote;
mod search_picker;
pub(super) mod selection;

use card::card;
pub(in crate::rune_ui) use custom::fixture_custom;
pub(in crate::rune_ui) use selection::{fixture, fixture_device, fixture_opencode_remote_scene};

/// Opens the Remote dictation settings dialog when its lab is available.
pub(in crate::rune_ui) fn open(ui: &mut Ui) {
    if !remote_dictation_available(&ui.settings) {
        return;
    }
    ui.open_modal(Modal::RemoteDictation);
}

/// Closes the Remote dictation settings dialog when it is the active modal.
pub(in crate::rune_ui) fn close(ui: &mut Ui) {
    ui.close_modal_if(Modal::RemoteDictation);
}

/// Closes an open overlay above the Remote dictation sheet, reporting whether
/// one was open so Escape leaves the sheet itself for the next press.
pub(in crate::rune_ui) fn close_overlay(ui: &mut Ui) -> bool {
    if ui.picker.remote.model_combo.is_open() {
        close_model_combo(ui);
        return true;
    }
    if custom::close_overlay(ui) {
        return true;
    }
    if matches!(ui.open, Some(Menu::Pick(_))) {
        ui.open = None;
        return true;
    }
    false
}

/// Tears down Remote dictation's transient dismissals and stops account or
/// catalog work when neither Dictation nor Annotate routes remotely.
pub(in crate::rune_ui) fn on_close(ui: &mut Ui) {
    close_overlay(ui);
    if !remote_transcription_enabled(&ui.settings) && !remote_annotate_enabled(&ui.settings) {
        deactivate(ui);
    }
}

/// Whether the `Annotate` usage switch applies on this platform and settings.
/// Reads build/OS capture support rather than `platform.scrawl` (which is
/// `None` until the native host's first poll, and in base UI fixtures).
pub(in crate::rune_ui) fn show_annotate_toggle(ui: &Ui) -> bool {
    cfg!(hex_capture)
        && ui.settings.capture.enabled
        && !crate::policy::Policy::current().locks(crate::policy::Lock::Annotate)
}

/// What the local speech model is used for given which tasks go remote.
pub(in crate::rune_ui) fn local_usage_summary(ui: &Ui) -> &'static str {
    let remote_dict = remote_transcription_enabled(&ui.settings);
    let show_annotate = show_annotate_toggle(ui);
    let remote_ann = remote_annotate_enabled(&ui.settings) && show_annotate;
    match (remote_dict, remote_ann) {
        (false, false) => tr("Used for all speech"),
        (true, false) if show_annotate => {
            tr("Used for Annotate, meetings, live streams, files, and local API")
        }
        (true, false) | (true, true) => tr("Used for meetings, live streams, files, and local API"),
        (false, true) => tr("Used for dictation, meetings, live streams, files, and local API"),
    }
}

fn local_note(key: &str, copy: &str, p: controls::Paint) -> rune::El {
    text(copy.to_owned())
        .key(key)
        .font(controls::DESCRIPTION)
        .color(p.muted())
        .mx(controls::METRICS.row_px)
        .wrap()
}

/// The Remote dictation settings sheet: Card 1 holds the backend tabs and
/// their settings; Card 2 (`Use remote for`) holds the shared usage switches.
pub(in crate::rune_ui) fn modal(ui: &Ui, p: controls::Paint) -> Vec<El> {
    let c = &p.k.c;
    let mut overlays = Vec::new();
    let title = tr("Remote dictation");
    let ready = readiness(ui).is_ready();
    let dictation_on = ui.settings.remote_transcription.use_for.dictation;
    let annotate_on = ui.settings.remote_transcription.use_for.annotate;
    let any_on = dictation_on || annotate_on;
    let max_width = controls::ModalWidth::Wide.px();
    let panel_width = if p.viewport.0 > 0.0 {
        max_width.min((p.viewport.0 - 2.0 * controls::MODAL.margin).max(0.0))
    } else {
        max_width
    };
    let card_edge = controls::METRICS.gutter - controls::METRICS.row_px;
    let card_width = (panel_width - 2.0 * (card_edge + p.hair)).max(0.0);
    let mut items = vec![card(ui, p, card_width, &mut overlays)];
    if !ready && !any_on {
        items.push(local_note(
            "remote-local-only-note",
            tr("Audio stays on this device until you connect a provider and turn it on."),
            p,
        ));
    } else {
        items.push(card::use_section(ui, p));
        items.push(local_note(
            "remote-use-local-note",
            tr("Meetings, live streams, files, and the local API always use your local speech model."),
            p,
        ));
    }
    let close_button = IconButton::new(p.k.glyph.close)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .label(tr("Close"))
        .on_press(close)
        .build(p.k)
        .key("close-remote-dictation");
    let header = row()
        .key("remote-dictation-header")
        .h(controls::METRICS.header_h)
        .pl(controls::METRICS.gutter)
        .pr(card_edge)
        .gap(8.0)
        .center_y()
        .child(
            text(title)
                .key("title")
                .role("heading")
                .level(2)
                .font(p.k.ty.body_medium)
                .color(p.text())
                .grow(1.0)
                .shrink()
                .truncate()
                .min_w(0.0),
        )
        .child(close_button);
    const SHADOW_ROOM: f32 = 4.0;
    let content = col()
        .key("body-content")
        .px(card_edge)
        .pt(SHADOW_ROOM)
        .pb(controls::MODAL.bottom)
        .gap(controls::MODAL.gap)
        .children(items);
    let body = crate::rune_ui::list_detail::fit_scroll_body(p.k, "remote-dictation-body", content)
        .mt(-SHADOW_ROOM);
    let panel = col()
        .key("remote-dictation-dialog")
        .role("dialog")
        .label(title)
        .w_full()
        .max_w(max_width)
        .radius(p.k.radius.xl)
        .fill(c.bg_base)
        .border(p.hair, c.border_weak)
        // Children sit inside the border, so their fills never paint over it.
        .padding(p.hair)
        .clip_soft(0.0)
        // Presses inside the panel stay inside.
        .on_press(|_: &mut Ui| {})
        .child(header)
        .child(body);
    let mut layers = Vec::from(controls::modal_sheet(p, "remote-dictation", panel, close));
    layers.extend(overlays);
    layers
}

#[derive(Default)]
pub(in crate::rune_ui) struct State {
    pub(in crate::rune_ui) console: console::State,
    pub(in crate::rune_ui) opencode: opencode::State,
    pub(in crate::rune_ui) opencode_remote: opencode_remote::State,
    pub(in crate::rune_ui) custom: custom::State,
    /// Shared search and open state for the single Model picker. Transient:
    /// switching tabs or Local/Remote closes it.
    pub(in crate::rune_ui) model_combo: rune_kit::ComboboxState,
    /// Whether the Model picker was open on the last poll, so opening it can
    /// close any quiet Select menu and vice versa.
    model_combo_was_open: bool,
    /// The merged OpenCode tab's remembered Local/Remote side. Transient:
    /// never persisted, so a fresh session defaults to Local.
    pub(in crate::rune_ui) opencode_remote_preferred: bool,
}

/// Closes the Model picker and clears its search query.
pub(super) fn close_model_combo(ui: &mut Ui) {
    ui.picker.remote.model_combo.close();
    ui.picker.remote.model_combo.search_mut().clear();
    ui.picker.remote.model_combo_was_open = false;
}

/// Switches the merged OpenCode tab between its Local and Remote server sides.
pub(super) fn switch_opencode_mode(ui: &mut Ui, tx: &mut Tx, remote: bool) {
    let next = if remote {
        RemoteTranscriptionBackend::OpencodeRemote
    } else {
        RemoteTranscriptionBackend::Opencode
    };
    if ui.settings.remote_transcription.backend == next {
        return;
    }
    ui.open = None;
    close_model_combo(ui);
    tx.settle();
    ui.update(|settings| {
        settings.remote_transcription.backend = next;
    });
    ui.picker.remote.opencode_remote_preferred = remote;
}

/// Remembers which side of the merged OpenCode tab the active backend names.
fn sync_opencode_preference(ui: &mut Ui) -> bool {
    let preferred = match ui.settings.remote_transcription.backend {
        RemoteTranscriptionBackend::OpencodeRemote => true,
        RemoteTranscriptionBackend::Opencode => false,
        _ => return false,
    };
    if ui.picker.remote.opencode_remote_preferred == preferred {
        return false;
    }
    ui.picker.remote.opencode_remote_preferred = preferred;
    true
}

pub(in crate::rune_ui) fn poll(ui: &mut Ui, tx: &mut Tx) -> bool {
    let mut changed = custom::sync(ui);
    changed |= opencode_remote::sync(ui);
    changed |= sync_opencode_preference(ui);
    let combo_open = ui.picker.remote.model_combo.is_open();
    if combo_open && !ui.picker.remote.model_combo_was_open {
        if ui.open.is_some() {
            ui.open = None;
            changed = true;
        }
    } else if combo_open && ui.open.is_some() {
        close_model_combo(ui);
        changed = true;
    }
    let shared_combo_new = combo_open && !ui.picker.remote.model_combo_was_open;
    ui.picker.remote.model_combo_was_open = ui.picker.remote.model_combo.is_open();
    changed |= custom::poll_combos(ui, shared_combo_new);
    changed |= console::poll(ui, tx);
    changed |= opencode::poll(ui, tx);
    changed |= opencode_remote::poll(ui, tx);
    changed
}

/// Cancels in-flight remote account or catalog work without clearing saved
/// selections or loaded catalogs.
pub(in crate::rune_ui) fn deactivate(ui: &mut Ui) {
    console::deactivate(ui);
    opencode::deactivate(ui);
    opencode_remote::deactivate(ui);
    ui.open = None;
    close_model_combo(ui);
    custom::close_combos(ui);
}

/// The active backend's effective API and image capability. No selected
/// model hides Screenshot for Console and OpenCode; Custom API follows its
/// protocol and Supports image input switch.
pub(in crate::rune_ui) fn effective_caps(ui: &Ui) -> Option<(RemoteModelApi, bool)> {
    match ui.settings.remote_transcription.backend {
        RemoteTranscriptionBackend::Console => console_rows::effective_caps(ui),
        RemoteTranscriptionBackend::Custom => {
            let custom = &ui.settings.remote_transcription.custom;
            Some((custom.protocol.api(), custom.effective_image_input()))
        }
        RemoteTranscriptionBackend::Opencode => opencode::effective_caps(ui),
        RemoteTranscriptionBackend::OpencodeRemote => opencode_remote::effective_caps(ui),
    }
}

fn opencode_model_display(ui: &Ui) -> String {
    let saved = &ui.settings.remote_transcription.opencode;
    if saved.model_id.trim().is_empty() {
        return tr("Choose a model").to_owned();
    }
    if let opencode::Catalog::Ready(models) = &ui.picker.remote.opencode.catalog {
        selection::model_display(models, &saved.provider_key, &saved.model_id)
    } else {
        saved.model_id.clone()
    }
}

/// Why the saved per-backend selection fields are incomplete or invalid,
/// independent of Console sign-in (which live and fixture UI read differently).
pub(in crate::rune_ui) fn selection_missing_reason(
    remote: &crate::app_settings::RemoteTranscriptionSettings,
) -> Option<crate::app_settings::RemoteSetupReason> {
    use crate::app_settings::{RemoteSetupReason, valid_http_base_url};
    let missing = || Some(RemoteSetupReason::ModelMissing);
    match remote.backend {
        RemoteTranscriptionBackend::Console => {
            if remote.console.provider_key.trim().is_empty()
                || remote.console.model_id.trim().is_empty()
            {
                missing()
            } else {
                None
            }
        }
        RemoteTranscriptionBackend::Custom => {
            if !remote.custom.base_url.trim().is_empty()
                && !valid_http_base_url(&remote.custom.base_url)
            {
                Some(RemoteSetupReason::InvalidBaseUrl)
            } else if remote.custom.model_id.trim().is_empty() {
                missing()
            } else {
                None
            }
        }
        RemoteTranscriptionBackend::Opencode => {
            if remote.opencode.provider_key.trim().is_empty()
                || remote.opencode.model_id.trim().is_empty()
            {
                missing()
            } else {
                None
            }
        }
        RemoteTranscriptionBackend::OpencodeRemote => {
            if !valid_http_base_url(&remote.opencode_remote.base_url) {
                Some(RemoteSetupReason::InvalidServerUrl)
            } else if remote.opencode_remote.provider_key.trim().is_empty()
                || remote.opencode_remote.model_id.trim().is_empty()
            {
                missing()
            } else {
                None
            }
        }
    }
}

/// Whether the selected remote backend can transcribe right now. Live UI
/// reads the real Console session; fixtures use the picker's auth state so
/// scenes and tests never touch host files.
pub(in crate::rune_ui) fn readiness(ui: &Ui) -> crate::app_settings::RemoteReadiness {
    use crate::app_settings::{
        RemoteBlockedReason, RemoteReadiness, RemoteSetupReason, backend_allowed_under,
    };
    if ui.live() {
        return crate::app_settings::remote_readiness(&ui.settings);
    }
    let remote = &ui.settings.remote_transcription;
    if !backend_allowed_under(remote.backend, crate::policy::Policy::current()) {
        return RemoteReadiness::Blocked {
            reason: RemoteBlockedReason::OpenCodeProcessingDisabled,
        };
    }
    if remote.backend == RemoteTranscriptionBackend::Console
        && !matches!(ui.picker.remote.console.auth, console::AuthState::SignedIn)
    {
        return RemoteReadiness::NeedsSetup {
            reason: RemoteSetupReason::SignInRequired,
        };
    }
    match selection_missing_reason(remote) {
        Some(reason) => RemoteReadiness::NeedsSetup { reason },
        None => RemoteReadiness::Ready,
    }
}

pub(super) fn model_display_for(ui: &Ui) -> String {
    let saved = &ui.settings.remote_transcription;
    match saved.backend {
        RemoteTranscriptionBackend::Console => {
            if saved.console.model_id.is_empty() {
                tr("Choose a model").to_owned()
            } else {
                selection::model_display(
                    &ui.picker.remote.console.models,
                    &saved.console.provider_key,
                    &saved.console.model_id,
                )
            }
        }
        RemoteTranscriptionBackend::Custom => {
            let id = saved.custom.model_id.trim();
            if id.is_empty() {
                tr("Choose a model").to_owned()
            } else if let Some(m) = crate::models_dev::model(&saved.custom.provider_id, id) {
                m.name.clone()
            } else {
                id.to_owned()
            }
        }
        RemoteTranscriptionBackend::Opencode => opencode_model_display(ui),
        RemoteTranscriptionBackend::OpencodeRemote => {
            let remote = &saved.opencode_remote;
            let model_id = remote.model_id.trim();
            if model_id.is_empty() {
                tr("Choose a model").to_owned()
            } else if let opencode_remote::Catalog::Ready { models, .. } =
                &ui.picker.remote.opencode_remote.catalog
            {
                selection::model_display(models, &remote.provider_key, model_id)
            } else {
                model_id.to_owned()
            }
        }
    }
}

/// General's remote row: what remote dictation is used for when ready, or
/// what still needs attention first. The selected model is shown on the
/// row's right-side value.
pub(in crate::rune_ui) fn general_summary(ui: &Ui) -> String {
    let ready = readiness(ui);
    if !ready.is_ready() {
        return tr(ready.summary()).to_owned();
    }
    let use_for = &ui.settings.remote_transcription.use_for;
    let dictation = use_for.dictation;
    let annotate = use_for.annotate && show_annotate_toggle(ui);
    match (dictation, annotate) {
        (true, true) => tr("Used for dictation and Annotate").to_owned(),
        (true, false) => tr("Used for dictation").to_owned(),
        (false, true) => tr("Used for Annotate").to_owned(),
        (false, false) => tr("Off").to_owned(),
    }
}

/// The active saved remote provider's display name, or `None` for manual
/// Custom API, an empty provider key, and a model not chosen yet.
fn model_provider_for(ui: &Ui) -> Option<String> {
    let saved = &ui.settings.remote_transcription;
    let (models, provider_key) = match saved.backend {
        RemoteTranscriptionBackend::Console => {
            if saved.console.model_id.trim().is_empty() {
                return None;
            }
            (
                ui.picker.remote.console.models.as_slice(),
                saved.console.provider_key.as_str(),
            )
        }
        RemoteTranscriptionBackend::Custom => {
            if saved.custom.model_id.trim().is_empty() {
                return None;
            }
            return crate::models_dev::provider(&saved.custom.provider_id)
                .map(|provider| provider.name.clone());
        }
        RemoteTranscriptionBackend::Opencode => {
            if saved.opencode.model_id.trim().is_empty() {
                return None;
            }
            let models = match &ui.picker.remote.opencode.catalog {
                opencode::Catalog::Ready(models) => models.as_slice(),
                _ => &[],
            };
            (models, saved.opencode.provider_key.as_str())
        }
        RemoteTranscriptionBackend::OpencodeRemote => {
            if saved.opencode_remote.model_id.trim().is_empty() {
                return None;
            }
            let models = match &ui.picker.remote.opencode_remote.catalog {
                opencode_remote::Catalog::Ready { models, .. } => models.as_slice(),
                _ => &[],
            };
            (models, saved.opencode_remote.provider_key.as_str())
        }
    };
    (!provider_key.trim().is_empty()).then(|| selection::provider_display(models, provider_key))
}

/// General's separate Remote dictation row, below the local Speech model row.
pub(in crate::rune_ui) fn general_row(ui: &Ui, p: super::super::controls::Paint) -> rune::El {
    let summary = general_summary(ui);
    let model = model_display_for(ui);
    let placeholder = model == tr("Choose a model");
    let provider = if placeholder {
        None
    } else {
        model_provider_for(ui)
    };
    let accessible = provider
        .as_ref()
        .map_or_else(|| model.clone(), |provider| format!("{model}, {provider}"));
    let c = &p.k.c;
    let mut control = row()
        .key("remote-dictation-control")
        .role("button")
        .label(tr("Remote dictation"))
        .a11y_value(accessible)
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .h(24.0)
        .pl(8.0)
        .pr(4.0)
        .mr(-super::super::controls::METRICS.value_bleed)
        .gap(4.0)
        .center_y()
        .radius(p.k.radius.sm)
        .hover(c.hover)
        .press(c.pressed)
        .on_press(open);
    let mut value = row()
        .key("value-group")
        .gap(6.0)
        .center_y()
        .shrink()
        .min_w(0.0);
    if let Some(provider) = provider {
        value = value.child(
            text(provider)
                .key("provider")
                .font(p.k.ty.small)
                .color(p.muted())
                .shrink()
                .min_w(0.0)
                .truncate()
                .a11y_hidden(),
        );
    }
    value = value.child(
        text(model)
            .key("value")
            .font(super::super::controls::value_font(p))
            .color(c.text_base)
            .shrink()
            .min_w(0.0)
            .truncate()
            .a11y_hidden(),
    );
    control = control.child(value).child(
        rune::icon(&rune_theme_opencode::icons::CHEVRON_RIGHT, 16.0)
            .key("chevron")
            .color(c.icon_muted)
            .a11y_hidden(),
    );
    super::super::controls::icon_described_row(
        p,
        "remote-dictation-row",
        &super::super::icons::SPEAKER,
        tr("Remote dictation"),
        Some((summary, p.muted())),
        control,
    )
}
