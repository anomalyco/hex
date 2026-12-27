//! General starts with the shortcut, language and model. Agent prompts follow,
//! then the microphone and playback controls together in Audio.

use crate::rune_ui::lists::row_button;
use std::path::Path;
use std::time::Duration;

use rune::{Color, El, Tx, col, el, row, text};
use rune_kit::Placement;

#[cfg(target_os = "macos")]
use super::controls::icon_button;
use super::controls::{
    self, ButtonKind, CardRow, DEVICE_SELECT_WIDTH, KeySize, Paint, card, folding,
    icon_described_row, icon_row, icon_toggle_row, key_tray, keycap, note, pressable_row,
    quiet_button, row_switch, value_button, value_font,
};
use super::icons::*;
use super::lists::{PermissionControl, permission_control, slider};
use super::platform::PlatformRequest;
use super::settings::{self as s, Capture, Face};
use super::{Menu, Pane, Request, ShortcutTarget, Ui};
use crate::app_settings::{IndicatorPosition, RecordingAudioBehavior, UpdateChannel};
use crate::desktop::host::DesktopAction;
use crate::desktop::i18n::{tr, tr_fill, tr_named};
use crate::desktop::login_item::LoginItemStatus;
use crate::desktop::onboarding::PermissionKind;
use crate::transcription::models as transcription_models;

pub(in crate::rune_ui) mod chinese;
mod model_switch;
pub(in crate::rune_ui) mod my_languages;
mod page;
mod page_v2;
mod select;
mod shortcuts;

/// Labs › More dictation shortcuts (macOS): General's extra shortcut rows.
#[cfg(target_os = "macos")]
mod extra_shortcuts;

pub(super) use self::page::{pane, shows_keep_audio};
pub(super) use self::page_v2::{rows_v2, search_copy, search_group, v2_copy};
pub(super) use self::select::{quiet_select, quiet_select_sized, quiet_select_width};
pub(super) use self::shortcuts::shortcut_rows;

// ---------------------------------------------------------------------------
// The basics

fn basics(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    card(p, "basics", basics_rows(ui, p, layer))
}

/// The basics card's rows, which Labs › New settings window spreads over its
/// groups.
fn basics_rows(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> Vec<CardRow> {
    use super::platform_settings::{SIDES, picked_side, side_binding};
    let remote_available = crate::app_settings::remote_dictation_available(&ui.settings);
    let remote_enabled = crate::app_settings::remote_transcription_enabled(&ui.settings);
    let local_note = |missing: bool| {
        let used = super::picker::remote::local_usage_summary(ui);
        if missing {
            format!("{} · {}", tr("Not installed"), used)
        } else {
            used.to_owned()
        }
    };
    let model = transcription_models::definition(ui.settings.transcription.model);
    let mut rows = Vec::<CardRow>::new();
    if ui.records_shortcuts() {
        rows.extend(shortcut_rows(
            ui,
            p,
            "dictation-shortcut",
            &KEYBOARD,
            tr("Dictation shortcut"),
            ShortcutTarget::Dictation,
            None,
        ));
        rows.push(super::shortcut_mode::row(ui, p).into());
        if let Some(side) = picked_side(ui, ShortcutTarget::Dictation) {
            rows.push(side_row(
                ui,
                p,
                "dictation-side",
                side,
                |ui, index| {
                    let target = ShortcutTarget::Dictation;
                    if let Some(candidate) = side_binding(&ui.settings, target, SIDES[index]) {
                        ui.update(|settings| s::set_binding(settings, target, candidate));
                    }
                },
                layer,
            ));
        }
        // Toggle has a cancel shortcut; the other modes have one only while
        // Labs › Cancel in any mode is on.
        if ui.settings.shortcut_mode == crate::dictation::ShortcutMode::Toggle
            || ui.settings.cancel_in_any_mode()
        {
            let (_, cancel) = page::cancel_rows(ui, p);
            rows.extend(cancel);
        }
        // Labs › Second dictation shortcut: another key that dictates like
        // the one above, such as on an external keyboard.
        if crate::labs::Feature::SecondDictationShortcut.on(&ui.settings) {
            rows.extend(shortcut_rows(
                ui,
                p,
                "second-dictation-shortcut",
                &KEYBOARD,
                tr("Second dictation shortcut"),
                ShortcutTarget::SecondDictation,
                None,
            ));
        }
        // Labs › Model switch shortcut: one key that swaps dictation to the
        // other speech model and language, and back.
        if crate::labs::Feature::ModelSwitchShortcut.on(&ui.settings) {
            rows.extend(model_switch::rows(ui, p, layer));
        }
        // Labs › More dictation shortcuts (macOS): up to four more keys that
        // each dictate like the one above, each with its own shortcut mode.
        #[cfg(target_os = "macos")]
        if crate::labs::Feature::MoreDictationShortcuts.on(&ui.settings) {
            rows.extend(extra_shortcuts::rows(ui, p, layer));
        }
        // Labs › Terminal paste shortcut (Windows, Linux): another key that
        // dictates like the one above and always pastes with Ctrl+Shift+V.
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        if crate::labs::Feature::TerminalPasteShortcut.on(&ui.settings) {
            rows.extend(shortcut_rows(
                ui,
                p,
                "terminal-paste-shortcut",
                &KEYBOARD,
                tr("Terminal paste shortcut"),
                ShortcutTarget::TerminalPaste,
                Some(tr(
                    "Another dictation shortcut that always pastes with Ctrl+Shift+V",
                )),
            ));
        }
        // Annotate's shortcut beside dictation's on Linux, where the desktop
        // lists both and a lone F9 is otherwise easy to miss (#723).
        #[cfg(all(target_os = "linux", hex_capture))]
        if ui.platform.scrawl.is_some() && ui.settings.capture.enabled {
            rows.extend(shortcut_rows(
                ui,
                p,
                "annotate-shortcut",
                &super::sidebar::SCRAWL_ICON,
                tr("Annotate"),
                ShortcutTarget::Capture,
                None,
            ));
        }
        if let Some(row) = configure_shortcuts_row(ui, p) {
            rows.push(row.into());
        }
    } else if crate::labs::Feature::ModelSwitchShortcut.on(&ui.settings) {
        // The desktop binds the key (Desktop shortcuts lists its command),
        // but the other model is still Hex's to choose (#4606).
        rows.extend(model_switch::rows(ui, p, layer));
    }
    rows.push(language_row(ui, p, layer).into());
    rows.extend(chinese::rows(ui, p, layer));
    rows.extend(my_languages::rows(ui, p, layer));
    let picker_button = value_button(
        p,
        "transcription-control",
        tr("Speech model"),
        model.name.as_ref(),
        &rune_theme_opencode::icons::CHEVRON_RIGHT,
        super::picker::open,
    );
    // A model whose file is already here is checked, not downloaded: say
    // that instead of showing a download bar at zero.
    let checking = ui.view.as_ref().and_then(|view| {
        (view.transcription.preparing == Some(ui.settings.transcription.model))
            .then_some(view.transcription.preparation_stage)
            .flatten()
    });
    let checking = match checking {
        Some(transcription_models::ModelPreparationStage::Verifying) => Some(tr("Verifying model")),
        Some(transcription_models::ModelPreparationStage::Loading) => Some(tr("Loading model")),
        _ => None,
    };
    let (description, control) = match (missing_model(ui), checking) {
        (Some(_), Some(label)) if !remote_enabled => {
            (Some((label.to_string(), p.muted())), picker_button)
        }
        // Hex can't listen without the selected model: say so, with the
        // download's progress, or Download and Add model file… when none
        // runs, as after Continue without a model (#894).
        (Some(progress), _) if !remote_enabled => {
            let description = match (
                progress.downloading,
                super::model_import::download_failure(ui),
            ) {
                (Some(_), _) => (
                    tr("Hex can't listen until the speech model has downloaded").to_string(),
                    p.muted(),
                ),
                (None, Some(error)) => {
                    (tr_fill("No speech model installed: {}", &error), p.danger())
                }
                (None, None) => (
                    tr("No speech model installed. Download one or add a model file.").to_string(),
                    p.danger(),
                ),
            };
            let controls = row().key("transcription-controls").gap(8.0).center_y();
            let controls = match progress.downloading {
                Some(fraction) => controls.child(
                    rune_kit::Progress::new(Some(fraction))
                        .show_value()
                        .build(p.k)
                        .key("transcription-progress")
                        .w(120.0),
                ),
                None => controls
                    .child(row_button(
                        p,
                        "transcription-download",
                        tr("Download"),
                        ButtonKind::Secondary,
                        |ui: &mut Ui, _| {
                            let selection = ui.settings.transcription.clone();
                            ui.send(Request::ChooseModel {
                                model: selection.model,
                                language: selection.language,
                            });
                        },
                    ))
                    .child(super::model_import::use_file_button(ui, p)),
            };
            (Some(description), controls.child(picker_button))
        }
        (Some(_), _) => (Some((local_note(true), p.muted())), picker_button),
        (None, _) if remote_available => (
            s::transcription_status(ui, p).or_else(|| Some((local_note(false), p.muted()))),
            picker_button,
        ),
        (None, _) => (s::transcription_status(ui, p), picker_button),
    };

    rows.push(
        icon_described_row(
            p,
            "transcription",
            &WAVE,
            tr("Speech model"),
            description,
            control,
        )
        .into(),
    );
    if remote_available {
        rows.push(super::picker::remote::general_row(ui, p).into());
    }
    rows
}

/// The selected speech model's download, while it is not installed, so
/// Hex can't listen yet. Fixtures that name no installed models say nothing,
/// so their rows never depend on this machine's models.
pub(super) fn missing_model(ui: &Ui) -> Option<crate::desktop::onboarding::ModelProgress> {
    if !ui.live() && ui.picker.installed.is_none() {
        return None;
    }
    // A saved import that is missing or changed: Hex listens with a
    // downloaded model in its place, and the row's notice says how to fix it.
    if ui.settings.transcription.model.is_labs_gated()
        && super::model_import::selection_notice(ui).is_some()
    {
        let fallback = crate::transcription::custom_models::fallback();
        let model = transcription_models::definition(fallback.model);
        if ui.picker.installed(&model, &fallback.language) {
            return None;
        }
    }
    let (installed, progress) = super::onboarding::progress(ui);
    (!installed).then_some(progress)
}

/// The desktop's own dialog for the shortcuts its portal bound, where the
/// user changes a trigger the desktop kept from an earlier binding.
fn configure_shortcuts_row(ui: &Ui, p: Paint) -> Option<El> {
    ui.view
        .as_ref()
        .is_some_and(|view| view.listener.shortcuts_configurable)
        .then(|| {
            icon_row(
                p,
                "configure-shortcuts",
                &KEYBOARD,
                tr("Desktop shortcuts"),
                Some(tr("Change the keys your desktop gave Hex")),
                row_button(
                    p,
                    "configure-shortcuts-control",
                    tr("Open"),
                    ButtonKind::Secondary,
                    |ui: &mut Ui, _| ui.send(Request::Desktop(DesktopAction::ConfigureShortcuts)),
                ),
            )
        })
}

/// State the active microphone policy alongside the device.
fn microphone_release_row(ui: &Ui, p: Paint) -> CardRow {
    if rows_v2(ui) {
        return page_v2::keep_mic_ready_row(ui, p);
    }
    let release = ui.settings.release_microphone_while_idle;
    let description = if !release {
        tr("The mic stays ready so dictation starts instantly. Your system shows it in use.")
            .to_owned()
    } else if crate::labs::Feature::KeepMicrophoneOpen.on(&ui.settings)
        && let Some(delay) = ui.settings.labs.keep_microphone_open_for()
    {
        tr_fill(
            "The mic stays open for {} after each dictation",
            &tr_fill("{} s", &delay.as_secs().to_string()),
        )
    } else {
        tr("The mic opens only while you dictate. The first moment can be clipped.").to_owned()
    };
    icon_toggle_row(
        p,
        "microphone-mode",
        &MIC_OFF,
        tr("Turn off the mic when not dictating"),
        description.as_str(),
        release,
        |ui: &mut Ui| {
            let release = !ui.settings.release_microphone_while_idle;
            ui.update(|settings| settings.release_microphone_while_idle = release);
        },
    )
    .into()
}

/// Labs › Also pause the browser's permission, under Pause media on macOS:
/// Hex hears the browser through System Audio Recording, asked for here,
/// never while you dictate.
fn pause_browser_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let on = ui.settings.pause_browser_media;
    let mut rows = Vec::new();
    if on {
        let control = if ui.platform.system_audio {
            PermissionControl::Allowed
        } else if ui.platform.asked(PermissionKind::SystemAudio) {
            PermissionControl::Waiting
        } else {
            PermissionControl::Allow
        };
        rows.push(icon_row(
            p,
            "pause-browser-audio",
            &SPEAKER,
            tr("Screen & System Audio Recording"),
            Some(tr("Lets Hex hear whether a tab is playing")),
            permission_control(
                p,
                "pause-browser-allow",
                control,
                ButtonKind::Secondary,
                |ui: &mut Ui| ui.ask(PlatformRequest::SystemAudio),
            ),
        ));
    }
    rows
}

/// The dictation language, always offered above Speech model so any language
/// is one pick away even while a single-language model runs.
fn language_row(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let selection = &ui.settings.transcription;
    let codes = super::picker::language_choices(ui);
    let labels: Vec<&'static str> = codes
        .iter()
        .map(|code| transcription_models::language_name(code))
        .collect();
    let selected = codes
        .iter()
        .position(|code| *code == selection.language)
        .unwrap_or(0);
    let control = pick_select(
        ui,
        p,
        "transcription-language",
        tr("Language"),
        labels,
        selected,
        move |ui, index| {
            if let Some(code) = codes.get(index).copied() {
                super::picker::choose_language(ui, code);
            }
        },
        layer,
    );
    let fallback = super::picker::fallback_note(ui);
    icon_row(
        p,
        "transcription-language",
        &LANGUAGES,
        v2_copy(rows_v2(ui), tr("Dictation language"), tr("Language")),
        fallback.as_deref(),
        control,
    )
}

/// The microphone with the input it resolves to, why another input stands
/// in, and the listing's error while its menu is open.
fn microphone_rows(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> Vec<CardRow> {
    let settings = &ui.settings;
    let listed = ui.microphones.as_ref().ok();
    let default_name = listed.and_then(|devices| devices.system_default.as_deref());
    let missing = s::missing_microphone(ui);
    // A MacBook's built-in microphone is off while its lid is closed.
    let off = listed.and_then(|devices| devices.off_with_lid_closed.as_deref());
    let saved_off = settings
        .microphone
        .as_deref()
        .filter(|saved| off == Some(*saved));
    // The value always names the input in use, so a missing saved
    // microphone shows the system default standing in for it.
    let (microphone, detail) = match (&settings.microphone, missing.or(saved_off)) {
        (Some(saved), None) => (saved.clone(), None),
        _ => (
            tr("System default").to_owned(),
            default_name.map(str::to_owned),
        ),
    };
    let mac = ui.platform.caps.os == super::platform::Os::Macos;
    let lid_note = |built_in: &str| match default_name {
        Some(name) => tr_named(
            "{built_in} is off while the lid is closed, so Hex listens to {input}",
            &[("built_in", built_in), ("input", name)],
        ),
        None => tr_fill("{} is off while the lid is closed", built_in),
    };
    let microphone_note = listed.and_then(|devices| match &settings.microphone {
        // Linux records through ALSA's default device, which here goes to a
        // sound card directly, so no listed microphone is reached (#3970).
        _ if devices.default_bypasses_sound_server => Some(
            tr("Hex is recording from another sound card, not this microphone. Install pipewire-alsa, then restart Hex.")
                .to_owned(),
        ),
        Some(_) if saved_off.is_some() => saved_off.map(lid_note),
        Some(_) => missing.map(|saved| {
            if mac {
                tr_fill("{} isn't connected. Using your Mac's input.", saved)
            } else {
                tr_fill("{} isn't connected. Using the system input.", saved)
            }
        }),
        None if devices.default_is_hex_microphone => default_name.map(|name| {
            tr_fill(
                "Hex Microphone is the system default, so Hex listens to {}",
                name,
            )
        }),
        None if devices.default_is_off_with_lid_closed => off.map(lid_note),
        None => devices
            .bluetooth_default_passed_over
            .as_deref()
            .zip(default_name)
            .map(|(bluetooth, input)| {
                tr_named(
                    "{bluetooth} is Bluetooth, so Hex listens to {input}",
                    &[("bluetooth", bluetooth), ("input", input)],
                )
            }),
    });
    vec![
        icon_row(
            p,
            "microphone",
            &MIC,
            tr("Microphone"),
            microphone_note.as_deref(),
            mic_value(ui, p, &microphone, detail.as_deref(), layer),
        )
        .into(),
        folding(
            "devices-error-fold",
            match (ui.open, &ui.microphones) {
                (Some(Menu::Microphone), Err(error)) => {
                    Some(note("devices-error", error, p.danger()))
                }
                _ => None,
            },
        ),
    ]
}

/// The level and the input in use, drawn like the kit's borderless select,
/// opening every input.
fn mic_value(ui: &Ui, p: Paint, microphone: &str, detail: Option<&str>, layer: &mut Vec<El>) -> El {
    let c = &p.k.c;
    let label = match detail {
        Some(detail) => format!("{microphone}, {detail}"),
        None => microphone.to_owned(),
    };
    // Read as the microphone choice with the input in use as its value. The
    // level bars stay out of the tree: they change many times a second.
    let trigger = row()
        .key("microphone-control")
        .role("button")
        .label(tr("Microphone"))
        .a11y_value(label)
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .h(24.0)
        .pl(6.0)
        .pr(4.0)
        .gap(6.0)
        .center_y()
        .radius(p.k.radius.sm)
        .hover(c.hover)
        .press(c.pressed)
        .on_press(|ui: &mut Ui| s::toggle_menu(ui, Menu::Microphone))
        .child(ui.mic_level.bars(p).a11y_hidden())
        .child(
            text(detail.unwrap_or(microphone).to_string())
                .key("value")
                .font(value_font(p))
                .color(c.text_base)
                .truncate()
                .a11y_hidden(),
        )
        .child(
            rune::icon(p.k.glyph.chevron_down, 16.0)
                .key("chevron")
                .color(c.icon_muted)
                .a11y_hidden(),
        );
    let mut menu = rune_kit::Menu::new("microphone-menu")
        .trigger(trigger)
        .placement(Placement::BottomEnd)
        .gutter(4.0)
        .min_width(DEVICE_SELECT_WIDTH)
        .open(ui.open == Some(Menu::Microphone))
        .on_close(|ui: &mut Ui| ui.open = None);
    for choice in s::microphone_choices(ui) {
        let mut item = rune_kit::MenuItem::new(choice.label).checked(choice.selected);
        if let Some(detail) = choice.detail {
            item = item.shortcut(detail);
        }
        menu = menu.item(item.on_select(move |ui: &mut Ui| (choice.choose)(ui)));
    }
    menu.build(p.k, layer).mr(-super::METRICS.value_bleed)
}

/// How often the microphone row follows the level while audio arrives.
const LEVEL_STEPS: f32 = 6.0;
/// A meter's next level for the latest `peak`: it rises at once and falls
/// over a few polls.
fn follow_level(level: f32, peak: f32) -> f32 {
    (peak * 3.0).clamp(0.0, 1.0).max(level - 0.12)
}
/// `level` in the steps a meter shows, so it redraws only when they change.
fn level_step(level: f32) -> u8 {
    (level * LEVEL_STEPS).round() as u8
}
/// `level` rounded to the step a meter shows.
fn shown_level(level: f32) -> f32 {
    f32::from(level_step(level)) / LEVEL_STEPS
}
const MIC_LEVEL: f32 = 14.0;
/// Three short bars, as tall as Hex hears it.
fn mic_bars(p: Paint, level: f32, tint: Color) -> El {
    const WEIGHTS: [f32; 3] = [0.6, 1.0, 0.75];
    let mut bars = row()
        .key("level")
        .size(MIC_LEVEL, MIC_LEVEL)
        .gap(2.0)
        .center();
    for (index, weight) in WEIGHTS.into_iter().enumerate() {
        // Uneven at rest too, so the bars never read as an ellipsis.
        let height = (2.0 + weight * 4.0 + level * weight * 8.0).round();
        bars = bars.child(
            el().key(format!("bar{index}"))
                .size(2.0, height)
                .radius(1.0)
                .fill(if level > 0.0 { p.text() } else { tint }),
        );
    }
    bars
}

const LEVEL_FRAME: Duration = Duration::from_millis(33);

/// What the microphone row's level shows: the audio Hex receives from the
/// microphone in use, or nothing while none arrives (released while idle,
/// failed, or not allowed), as flat, dimmed bars.
pub(super) struct MicLevel {
    /// 0 to 1.
    level: f32,
    pub(super) receiving: bool,
    /// The poll clock when the next level frame is due.
    frame_at: f64,
    /// Scenes: a recording played from virtual time zero instead of the
    /// microphone.
    recording: Option<(Vec<f32>, u32)>,
}

impl Default for MicLevel {
    /// A quiet room, as fixtures show it.
    fn default() -> Self {
        Self {
            level: 0.0,
            receiving: true,
            frame_at: 0.0,
            recording: None,
        }
    }
}

impl MicLevel {
    /// No audio arriving.
    pub(super) fn closed() -> Self {
        Self {
            receiving: false,
            ..Self::default()
        }
    }

    /// Plays the mono WAV at `path` from virtual time zero.
    pub(super) fn playing(path: &Path) -> Self {
        Self {
            recording: crate::audio::voice_filter::read_wav_mono_f32(path).ok(),
            ..Self::default()
        }
    }

    /// Takes the latest peak, `None` when no audio arrived lately; true
    /// when what shows changed.
    pub(super) fn hear(&mut self, peak: Option<f32>) -> bool {
        let before = self.shown();
        match peak {
            Some(peak) => {
                self.receiving = true;
                self.level = follow_level(self.level, peak);
            }
            None => {
                self.receiving = false;
                self.level = 0.0;
            }
        }
        before != self.shown()
    }

    fn shown(&self) -> (bool, u8) {
        (self.receiving, level_step(self.level))
    }

    /// Whether the bars show a level, so the next frames can move them.
    pub(super) fn moving(&self) -> bool {
        self.receiving && level_step(self.level) > 0
    }

    /// The recording's peak over the frame before `clock`, or `None` once
    /// it has played.
    fn recording_peak(&self, clock: f64) -> Option<Option<f32>> {
        let (samples, rate) = self.recording.as_ref()?;
        let end = (clock * f64::from(*rate)) as usize;
        let start = end.saturating_sub((LEVEL_FRAME.as_secs_f64() * f64::from(*rate)) as usize);
        Some((start < samples.len()).then(|| {
            samples[start..end.min(samples.len())]
                .iter()
                .fold(0.0_f32, |peak, s| peak.max(s.abs()))
        }))
    }

    pub(super) fn bars(&self, p: Paint) -> El {
        let tint = if self.receiving {
            p.faint()
        } else {
            p.k.c.border_strong
        };
        mic_bars(p, shown_level(self.level), tint)
    }
}

/// Follows the microphone's level while General shows in a visible window
/// (a scene's recording also plays headless), waking at a UI rate only while
/// the bars show a level; the window's own tick notices audio rising again. It only reads the level the audio owner stores, so it
/// never opens a microphone, including one released while idle. True when
/// the row changed.
pub(super) fn poll_level(ui: &mut Ui, clock: f64, tx: &mut Tx) -> bool {
    if ui.pane != Pane::General || ui.labs_open || ui.tour.is_some() {
        return false;
    }
    let visible = ui.window.as_ref().is_none_or(rune::AppHandle::is_visible);
    let (peak, playing) = match ui.mic_level.recording_peak(clock) {
        Some(peak) => (peak.or(Some(0.0)), peak.is_some()),
        None if ui.live() && visible => (crate::audio::input_level::recent(), true),
        // Other fixtures keep the level they set.
        _ => return false,
    };
    let level = &mut ui.mic_level;
    let changed = level.hear(peak);
    // Frames follow the bars only while they stand above rest (a level still
    // falling finishes, even once a recording has played) or a scene's
    // recording plays. A quiet room's noise shows nothing, so it waits for
    // the window's tick instead of waking the window 30 times a second.
    let recording = level.recording.is_some() && playing;
    if (level.moving() || recording) && clock >= level.frame_at {
        level.frame_at = clock + LEVEL_FRAME.as_secs_f64();
        tx.wake_after(LEVEL_FRAME);
    }
    changed
}

/// Launch at login, driven by the OS's login item: macOS's `SMAppService`
/// (which may need approval), Windows's `Run` key, or Linux's XDG autostart
/// entry.
fn launch_at_login_rows(ui: &Ui, p: Paint) -> Vec<CardRow> {
    if !ui.platform.caps.launch_at_login {
        return Vec::new();
    }
    let status = ui.platform.login_item;
    let control = match status {
        None => text(if ui.platform.login_item_checking {
            tr("Checking…")
        } else {
            tr("Unavailable")
        })
        .key("login-item-status")
        .font(controls::DESCRIPTION)
        .color(p.muted()),
        Some(LoginItemStatus::RequiresApproval) => row_button(
            p,
            "launch-at-login-approval",
            tr("Open settings"),
            ButtonKind::Secondary,
            |ui: &mut Ui, _| ui.ask(PlatformRequest::OpenLoginItemSettings),
        ),
        Some(_) => row_switch(p, ui.platform.login_item_on()),
    };
    let mut row = icon_row(
        p,
        "launch-at-login",
        &POWER,
        v2_copy(rows_v2(ui), tr("Open Hex at login"), tr("Launch at login")),
        None,
        control,
    );
    if matches!(
        status,
        Some(LoginItemStatus::Enabled | LoginItemStatus::Disabled)
    ) {
        row = pressable_row(row, ui.platform.login_item_on()).on_press(|ui: &mut Ui| {
            let enabled = !ui.platform.login_item_on();
            ui.ask(PlatformRequest::SetLaunchAtLogin(enabled));
        });
    }
    let mut rows: Vec<CardRow> = vec![row.into()];
    if let Some(error) = &ui.platform.login_item_error {
        rows.push(note("launch-at-login-error", error, p.danger()).into());
    }
    rows
}

/// Vocabulary and per-language recognition.
fn dictation(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> Vec<CardRow> {
    let settings = &ui.settings;
    let v2 = rows_v2(ui);
    let mut rows = Vec::<CardRow>::new();
    let vocabulary_note = super::vocabulary::unused_note(ui);
    let vocabulary_note = vocabulary_note
        .as_deref()
        .or(v2.then(|| tr("Names and terms Hex should spell your way")));
    rows.push(
        icon_row(
            p,
            "vocabulary",
            &BOOK,
            tr("Vocabulary"),
            vocabulary_note,
            value_button(
                p,
                "vocabulary-control",
                tr("Vocabulary"),
                &super::vocabulary::summary(ui),
                &rune_theme_opencode::icons::CHEVRON_RIGHT,
                super::vocabulary::open,
            ),
        )
        .into(),
    );
    // Labs › Switch model with keyboard language: its mappings, while on,
    // under a row naming the lab, as Calendars heads the meetings under it.
    if ui.platform.caps.keyboard_model_switching {
        rows.push(folding(
            "input-source-mappings",
            if settings.keyboard_model_switching.enabled {
                let mut mappings = vec![icon_row(
                    p,
                    "input-sources",
                    &KEYBOARD,
                    tr("Switch model with keyboard language"),
                    None,
                    el(),
                )];
                mappings.extend(s::input_source_rows(ui, p, layer));
                mappings
            } else {
                Vec::new()
            },
        ));
    }
    if ui.platform.caps.screen_vocabulary {
        rows.push(
            icon_toggle_row(
                p,
                "screen-vocabulary",
                &PANEL,
                v2_copy(v2, tr("Use names on screen"), tr("Words on screen")),
                v2_copy(
                    v2,
                    tr("Spells names from the window you're dictating into. Never saved"),
                    tr("Names in the window you're dictating into help Hex spell them. Never saved"),
                ),
                settings.screen_vocabulary,
                |ui: &mut Ui| {
                    let enabled = !ui.settings.screen_vocabulary;
                    ui.update(|settings| settings.screen_vocabulary = enabled);
                },
            )
            .into(),
        );
    }
    if ui.platform.caps.learn_from_corrections {
        rows.push(
            icon_toggle_row(
                p,
                "learn-from-corrections",
                &PEN,
                v2_copy(v2, tr("Learn from your fixes"), tr("Learn from corrections")),
                v2_copy(
                    v2,
                    tr("When you correct a pasted word, Hex adds it to Vocabulary"),
                    tr("When you fix a name in text Hex just pasted, Hex adds the corrected spelling to Vocabulary"),
                ),
                settings.learn_from_corrections,
                |ui: &mut Ui| {
                    let enabled = !ui.settings.learn_from_corrections;
                    ui.update(|settings| settings.learn_from_corrections = enabled);
                },
            )
            .into(),
        );
    }
    // macOS runs its models on Metal or Apple's speech engine.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    if ui.platform.caps.os != super::platform::Os::Macos {
        rows.push(speech_engine_row(ui, p, layer));
    }
    if v2 {
        rows.push(page_v2::indicator_row(ui, p, layer));
        return rows;
    }
    rows.push(pick_row(
        ui,
        p,
        "indicator",
        &PANEL,
        tr("Recording indicator"),
        vec![tr("Top"), tr("Bottom"), tr("Off")],
        match settings.indicator_position {
            IndicatorPosition::Top => 0,
            IndicatorPosition::Bottom => 1,
            IndicatorPosition::Hidden => 2,
        },
        |ui, index| {
            let position = [
                IndicatorPosition::Top,
                IndicatorPosition::Bottom,
                IndicatorPosition::Hidden,
            ][index];
            if ui.settings.indicator_position != position {
                ui.update(|settings| settings.indicator_position = position);
            }
        },
        layer,
    ));
    rows
}

/// The input device and what happens to other audio during dictation.
fn audio(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> Vec<CardRow> {
    let settings = &ui.settings;
    let v2 = rows_v2(ui);
    let mut rows = microphone_rows(ui, p, layer);
    rows.push(microphone_release_row(ui, p));
    rows.push(
        icon_toggle_row(
            p,
            "avoid-bluetooth-microphone",
            &BLUETOOTH,
            match (v2, ui.platform.caps.os == super::platform::Os::Macos) {
                (true, true) => tr("Prefer the Mac's mic over AirPods"),
                (true, false) => tr("Prefer another mic over Bluetooth"),
                (false, true) => tr("Use the Mac's microphone instead of Bluetooth"),
                (false, false) => tr("Use another microphone instead of Bluetooth"),
            },
            v2_copy(
                v2,
                tr("Bluetooth headsets sound worse while their mic is on"),
                tr("Keeps AirPods and other headsets out of call-quality audio"),
            ),
            ui.settings.avoid_bluetooth_microphone,
            |ui: &mut Ui| {
                let enabled = !ui.settings.avoid_bluetooth_microphone;
                ui.update(|settings| settings.avoid_bluetooth_microphone = enabled);
            },
        )
        .into(),
    );
    let behaviors = RecordingAudioBehavior::ALL;
    rows.push(pick_row(
        ui,
        p,
        "while-dictating",
        &MUTE,
        v2_copy(v2, tr("Other audio while dictating"), tr("While dictating")),
        behaviors
            .iter()
            .map(|behavior| tr(behavior.label()))
            .collect(),
        behaviors
            .iter()
            .position(|behavior| *behavior == settings.recording_audio_behavior)
            .unwrap_or(0),
        |ui, index| {
            let behavior = RecordingAudioBehavior::ALL[index];
            if ui.settings.recording_audio_behavior != behavior {
                ui.update(|settings| settings.recording_audio_behavior = behavior);
            }
        },
        layer,
    ));
    if settings.recording_audio_behavior == RecordingAudioBehavior::Duck {
        let volume = ui
            .duck_volume_drag
            .unwrap_or(settings.recording_duck_volume);
        rows.push(
            icon_row(
                p,
                "recording-duck-volume",
                &SPEAKER,
                tr("Lower to"),
                Some(tr("Percent of the current output volume")),
                slider(
                    p,
                    "recording-duck-slider",
                    tr("Volume while recording"),
                    volume,
                    format!("{:.0}%", volume * 100.0),
                    200.0,
                    |ui, value, done| {
                        let value = (value * 100.0).round() / 100.0;
                        ui.duck_volume_drag = if done { None } else { Some(value) };
                        if done {
                            ui.update(|settings| settings.recording_duck_volume = value);
                        }
                    },
                ),
            )
            .into(),
        );
    }
    if ui.platform.caps.os == super::platform::Os::Macos
        && settings.recording_audio_behavior == RecordingAudioBehavior::PauseMedia
    {
        rows.extend(pause_browser_rows(ui, p).into_iter().map(CardRow::from));
    }
    rows
}

/// Paste last and terminal paste (Linux and Windows).
fn pasting(ui: &Ui, p: Paint) -> Vec<CardRow> {
    let settings = &ui.settings;
    let mut rows = Vec::<CardRow>::new();
    if ui.records_shortcuts() {
        rows.extend(shortcut_rows(
            ui,
            p,
            "paste-last",
            &PASTE,
            tr("Paste last dictation"),
            ShortcutTarget::PasteLast,
            None,
        ));
    }
    if ui.platform.caps.terminal_paste {
        rows.push(
            icon_toggle_row(
                p,
                "terminal-paste",
                &TERMINAL,
                tr("Terminal paste"),
                tr("Paste with Ctrl+Shift+V so terminals accept it"),
                settings.paste_with_shift,
                |ui: &mut Ui| {
                    let enabled = !ui.settings.paste_with_shift;
                    ui.update(|settings| settings.paste_with_shift = enabled);
                },
            )
            .into(),
        );
    }
    if clipboard_note_shown(ui) {
        let copy = tr(
            "This desktop doesn't let Hex put your clipboard back after a paste. Turn on Labs › Restore clipboard on GNOME to try it.",
        );
        rows.push(note("clipboard-restore-note", copy, p.muted()).into());
    }
    rows
}

/// Output's note on a Wayland desktop without data-control (GNOME) while
/// Labs › Restore clipboard on GNOME is off.
fn clipboard_note_shown(ui: &Ui) -> bool {
    ui.platform.clipboard_unrestorable
        && !crate::labs::Feature::GnomeClipboardRestore.on(&ui.settings)
}

/// Login and launch, the Dock icon, sounds, the
/// interface language, and the update channel.
pub(super) fn application(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> Vec<CardRow> {
    let settings = &ui.settings;
    let v2 = rows_v2(ui);
    let mut rows = launch_at_login_rows(ui, p);
    if ui.platform.caps.listener_control {
        rows.push(
            icon_toggle_row(
                p,
                "enable-on-launch",
                &PLAY,
                tr("Start listening when Hex opens"),
                None,
                settings.enable_on_launch,
                |ui: &mut Ui| {
                    let enabled = !ui.settings.enable_on_launch;
                    ui.update(|settings| settings.enable_on_launch = enabled);
                },
            )
            .into(),
        );
    }
    if ui.platform.caps.dock_icon {
        rows.push(
            icon_toggle_row(
                p,
                "dock-icon",
                &DOCK,
                v2_copy(v2, tr("Show in Dock"), tr("Show Dock icon")),
                v2.then(|| tr("Hex always stays in the menu bar")),
                settings.show_dock_icon,
                |ui: &mut Ui| {
                    let show = !ui.settings.show_dock_icon;
                    ui.update(|settings| settings.show_dock_icon = show);
                },
            )
            .into(),
        );
    }
    let sounds = if settings.sound_effects {
        format!(
            "{} · {:.0}%",
            tr(settings
                .sound_theme
                .playing(crate::labs::Feature::RiseAndFallSounds.on(settings))
                .name()),
            s::sound_volume(settings) * 100.0
        )
    } else {
        tr("Off").to_owned()
    };
    rows.push(
        icon_row(
            p,
            "sound-set",
            &VOLUME,
            v2_copy(v2, tr("Dictation sounds"), tr("Sounds")),
            v2.then(|| tr("Play when dictation starts and stops")),
            value_button(
                p,
                "sound-set-control",
                tr("Sounds"),
                &sounds,
                &rune_theme_opencode::icons::CHEVRON_RIGHT,
                super::sound_sets::open,
            ),
        )
        .into(),
    );
    let languages = crate::desktop::i18n::language_menu_order();
    rows.push(pick_row(
        ui,
        p,
        "interface-language",
        &GLOBE,
        v2_copy(v2, tr("App language"), tr("Interface language")),
        languages.iter().map(|(_, name)| tr(name)).collect(),
        languages
            .iter()
            .position(|(code, _)| *code == settings.ui_language.as_deref())
            .unwrap_or(0),
        move |ui, index| {
            let code = languages[index].0.map(str::to_string);
            if ui.update(|settings| settings.ui_language = code.clone()) {
                crate::desktop::i18n::apply(code.as_deref());
            }
        },
        layer,
    ));
    if s::updates_itself(ui) && v2 {
        rows.push(page_v2::dev_builds_row(ui, p));
    } else if s::updates_itself(ui) {
        let shown = settings
            .updates
            .channel
            .unwrap_or_else(crate::updater::build_channel);
        rows.push(pick_row(
            ui,
            p,
            "update-channel",
            &REFRESH,
            tr("Update channel"),
            UpdateChannel::ALL
                .iter()
                .map(|channel| tr(channel.label()))
                .collect(),
            UpdateChannel::ALL
                .iter()
                .position(|item| *item == shown)
                .unwrap_or(0),
            |ui, index| {
                // Choosing the channel already in effect saves nothing, so an
                // unset channel keeps following the build.
                let channel = UpdateChannel::ALL[index];
                let shown = ui
                    .settings
                    .updates
                    .channel
                    .unwrap_or_else(crate::updater::build_channel);
                if channel != shown
                    && ui.update(|settings| settings.updates.channel = Some(channel))
                {
                    ui.send(Request::Desktop(DesktopAction::CheckForUpdates));
                }
            },
            layer,
        ));
    }
    rows
}

/// Left, Either, or Right for a modifier-only shortcut (macOS); sides that
/// would collide with another shortcut are left out.
pub(super) fn side_row(
    ui: &Ui,
    p: Paint,
    key: &'static str,
    side: crate::app_settings::ModifierSide,
    pick: fn(&mut Ui, usize),
    layer: &mut Vec<El>,
) -> CardRow {
    use super::platform_settings::SIDES;
    if rows_v2(ui) {
        return page_v2::side_row(ui, p, key, side, pick, layer);
    }
    pick_row(
        ui,
        p,
        key,
        &SIDE,
        tr("Shortcut side"),
        vec![tr("Left"), tr("Either"), tr("Right")],
        SIDES.iter().position(|s| *s == side).unwrap_or(1),
        pick,
        layer,
    )
}

// ---------------------------------------------------------------------------
// Shared pieces

/// The optional details at the foot of a pane start closed.
pub(super) fn advanced_open(ui: &Ui, pane: Pane) -> bool {
    ui.advanced.contains(&pane)
}

pub(super) fn disclosure_toggle(ui: &Ui, p: Paint, pane: Pane, label: &str) -> El {
    disclosure_link(
        p,
        "advanced-toggle",
        label,
        advanced_open(ui, pane),
        move |ui: &mut Ui| {
            if let Some(index) = ui.advanced.iter().position(|open| *open == pane) {
                ui.advanced.remove(index);
            } else {
                ui.advanced.push(pane);
            }
        },
    )
}

/// The one-line control that opens and closes a fold: its label and a
/// triangle that points down while `open`.
pub(super) fn disclosure_link(
    p: Paint,
    key: &str,
    label: &str,
    open: bool,
    flip: impl Fn(&mut Ui) + 'static,
) -> El {
    let c = &p.k.c;
    row()
        .key(key)
        .role("button")
        .label(label)
        .expanded(open)
        .min_h(super::METRICS.row_h_compact)
        .px(8.0)
        // Bleed the fill past the heading, keeping the words above the rows.
        .ml(tune!(p, heading_pad, super::METRICS.row_px) - 8.0)
        .gap(4.0)
        .center_y()
        .self_start()
        .radius(p.k.radius.md)
        .hover(c.hover)
        .press(c.pressed)
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .on_press(flip)
        .child(
            text(label)
                .key("title")
                .font(tune!(p, heading_font, heading_type, p.strong()))
                .color(tune!(p, heading_ink, heading_color, c.text_muted)),
        )
        .child(
            // The chevrons Labs' groups fold with.
            rune::icon(
                if open {
                    &super::list_detail::UNFOLDED
                } else {
                    &super::list_detail::FOLDED
                },
                14.0,
            )
            .key("arrow")
            .color(c.icon_muted),
        )
}

/// Where the speech model runs (#856): Auto, GPU or CPU, and why this
/// process runs on the CPU after a GPU failed.
#[cfg(any(target_os = "linux", target_os = "windows"))]
fn speech_engine_row(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> CardRow {
    use crate::app_settings::TranscriptionDevice;
    let device = ui.settings.transcription_device;
    let control = pick_select(
        ui,
        p,
        "speech-engine",
        tr("Speech engine"),
        vec![tr("Auto"), tr("GPU"), tr("CPU")],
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

/// An icon row choosing one of `labels` from a quiet select.
#[allow(clippy::too_many_arguments)]
pub(super) fn pick_row(
    ui: &Ui,
    p: Paint,
    key: &'static str,
    glyph: &'static rune::Icon,
    title: &str,
    labels: Vec<&'static str>,
    selected: usize,
    pick: impl Fn(&mut Ui, usize) + 'static,
    layer: &mut Vec<El>,
) -> CardRow {
    let control = pick_select(ui, p, key, title, labels, selected, pick, layer);
    icon_row(p, key, glyph, title, None, control).into()
}

/// The kit's borderless select, keyed `{key}-control`: the value and a
/// chevron, no field. Assistive technology reads it as `name`, with the
/// chosen label as its value.
#[allow(clippy::too_many_arguments)]
pub(super) fn pick_select(
    ui: &Ui,
    p: Paint,
    key: &'static str,
    name: &str,
    labels: Vec<&'static str>,
    selected: usize,
    pick: impl Fn(&mut Ui, usize) + 'static,
    layer: &mut Vec<El>,
) -> El {
    quiet_select(
        ui,
        p,
        Menu::Pick(key),
        format!("{key}-control"),
        name,
        labels.into_iter().map(str::to_owned).collect(),
        selected,
        pick,
        layer,
    )
}
/// The inset of an unbound shortcut's "Off" inside its button.
const OFF_PX: f32 = 8.0;

/// A shortcut's keys, pressed to record a new one; while recording, the
/// recorder's prompt in their place.
pub(super) fn keys_button(ui: &Ui, p: Paint, target: ShortcutTarget) -> El {
    let c = &p.k.c;
    let face = s::face(ui, target);
    let listening = matches!(
        ui.capture,
        Capture::Listening { target: active, .. } if active == target
    );
    let unbound =
        matches!(face, Face::Shortcut { .. }) && s::binding(&ui.settings, target).is_none();
    let content = match face {
        Face::Listening(_) => {
            let erasable = (p.rows_v2 && s::can_turn_off(target)).then_some(target);
            s::recorder_face(p, face, true, erasable).key("face")
        }
        Face::Shortcut { saved } => {
            let keys = match s::binding(&ui.settings, target) {
                Some(binding) => {
                    let caps = s::shortcut_caps(binding, false);
                    page_v2::shortcut_keys(p, &caps)
                }
                None => row()
                    .key("off")
                    .h(s::recorder_height(p))
                    .px(if p.rows_v2 { 4.0 } else { OFF_PX })
                    .center()
                    .child(
                        text(tr("Off"))
                            .key("label")
                            .font(value_font(p))
                            .color(p.faint()),
                    ),
            };
            row()
                .key("face")
                .gap(4.0)
                .center_y()
                .children(saved.then(|| {
                    rune::icon(&rune_theme_opencode::icons::CHECK_SMALL, 16.0)
                        .key("saved")
                        .color(p.success())
                }))
                .child(keys)
        }
    };
    let button = row()
        .key(s::hotkey_key(target))
        .role("button")
        .label(s::face_label(face))
        .center_y();
    let button = if p.rows_v2 {
        button.h(26.0).px(4.0)
    } else {
        button.padding(2.0)
    };
    let mut button = button
        // A key tray ends on the control rail; "Off" has no tray, so its
        // word does, and the hover fill hangs past it.
        .mr(if p.rows_v2 {
            if unbound { -8.0 } else { -4.0 }
        } else if unbound {
            -3.0 - OFF_PX
        } else {
            -3.0
        })
        .radius(p.k.radius.md)
        // While listening, keys reach the recorder rather than pressing it again.
        .focusable(!listening)
        .focus_ring(2.0, 0.0, c.border_focus)
        .on_press(move |ui: &mut Ui| s::begin_capture(ui, target))
        .child(col().key("content").child(content));
    if listening {
        button = button.fill(page_v2::recording_fill(p));
    } else {
        button = button.hover(c.hover).press(c.pressed);
    }
    button
}
