//! The Remote Dictation card: its three-tab switch and the active backend's
//! rows.

use rune::{Color, Cursor, El, Tx, row, text};
use rune_kit::{Button, ButtonVariant};

use super::super::super::controls::{self, ButtonKind, Paint, PushSize};
use super::super::super::platform::Os;
use super::{console_rows, custom, opencode};
use crate::app_settings::RemoteTranscriptionBackend;
use crate::desktop::i18n::tr;
use crate::rune_ui::Ui;

/// A row's push button: 24 pt tall, the height of a row's select.
pub(super) fn row_button_enabled(
    p: Paint,
    key: &str,
    label: &str,
    kind: ButtonKind,
    enabled: bool,
    press: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let variant = match kind {
        ButtonKind::Primary => ButtonVariant::Contrast,
        ButtonKind::Secondary => ButtonVariant::Neutral,
        ButtonKind::Danger => ButtonVariant::Danger,
    };
    let button = Button::new(label)
        .variant(variant)
        .disabled(!enabled)
        .on_press(press)
        .build_small_push(p.k)
        .key(key);
    #[cfg(hex_live_knobs)]
    let button = p.action(button, true);
    button
}

/// One settings-style row inside the Remote Dictation card, without the
/// settings search id so transient modal rows stay out of the global index.
pub(super) fn remote_row_lines(
    p: Paint,
    key: &str,
    title: &str,
    lines: Vec<(&'static str, String, Color)>,
    control: El,
) -> El {
    let extra = lines
        .into_iter()
        .map(|(line_key, line, color)| {
            text(line)
                .key(line_key)
                .font(controls::DESCRIPTION)
                .color(color)
                .shrink()
                .min_w(0.0)
                .wrap()
        })
        .collect();
    remote_row_extra(p, key, title, extra, control)
}

/// A settings-style row with styled subtitles already built for its copy column.
pub(super) fn remote_row_extra(
    p: Paint,
    key: &str,
    title: &str,
    extra: Vec<El>,
    control: El,
) -> El {
    let m = controls::METRICS;
    let described = !extra.is_empty();
    let height = if described {
        m.row_h_described
    } else {
        m.row_h
    };
    let py = if described { 8.0 } else { 4.0 };
    let mut copy = row_copy(p, title);
    for line in extra {
        copy = copy.child(line);
    }
    row()
        .key(key)
        .min_h(height)
        .px(m.row_px)
        .py(py)
        .gaps(8.0, 24.0)
        .center_y()
        .justify_between()
        .flex_wrap()
        .min_w(0.0)
        .radius(p.k.radius.md)
        .label(title)
        .child(copy)
        .child(control)
}

pub(super) fn remote_row(
    p: Paint,
    key: &str,
    title: &str,
    description: Option<(&'static str, String, Color)>,
    control: El,
) -> El {
    remote_row_lines(p, key, title, description.into_iter().collect(), control)
}

fn row_copy(p: Paint, title: &str) -> rune::El {
    rune::col()
        .key("copy")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(title.to_owned())
                .key("label")
                .font(p.row_title())
                .color(p.text())
                .shrink()
                .min_w(0.0)
                .wrap()
                .a11y_hidden(),
        )
}

/// A muted note for a backend blocked by managed policy.
pub(super) fn locked_note(p: Paint, key: &str) -> El {
    row()
        .key(key)
        .px(controls::METRICS.row_px)
        .py(10.0)
        .min_w(0.0)
        .child(
            text(crate::rune_ui::managed_note())
                .key("locked")
                .font(controls::DESCRIPTION)
                .color(p.muted())
                .wrap(),
        )
}

pub(super) fn toggle_screenshot_choice(ui: &mut Ui) {
    ui.update(|settings| {
        settings.remote_transcription.include_screenshot =
            !settings.remote_transcription.include_screenshot;
    });
}

fn backend_labels() -> [&'static str; 3] {
    [tr("Console"), tr("OpenCode"), tr("Custom API")]
}

fn active_tab(active: RemoteTranscriptionBackend) -> usize {
    match active {
        RemoteTranscriptionBackend::Console => 0,
        RemoteTranscriptionBackend::Opencode | RemoteTranscriptionBackend::OpencodeRemote => 1,
        RemoteTranscriptionBackend::Custom => 2,
    }
}

fn backend_tabs(p: Paint, active: RemoteTranscriptionBackend, body_fill: Color) -> El {
    let labels = backend_labels();
    let backends = [
        RemoteTranscriptionBackend::Console,
        RemoteTranscriptionBackend::Opencode,
        RemoteTranscriptionBackend::Custom,
    ];
    let active_index = active_tab(active);
    // Recessed tabs use a token that reads as a lower track in both themes.
    let track_fill = p.k.c.layer_02;
    let mut bar = row()
        .key("remote-backend")
        .role("tablist")
        .label(tr("Remote dictation"))
        .h(36.0)
        .w_full()
        .min_w(0.0);
    for (index, (backend, label)) in backends.iter().copied().zip(labels).enumerate() {
        let selected = index == active_index;
        let left_w = if index > 0 { p.hair } else { 0.0 };
        let right_w = if index + 1 < backends.len() {
            p.hair
        } else {
            0.0
        };
        let borders = if selected {
            [0.0, right_w, 0.0, left_w]
        } else {
            [0.0, 0.0, p.hair, 0.0]
        };
        let mut tab = row()
            .key(format!("segment{index}"))
            .role("tab")
            .label(label)
            .focusable(true)
            .cursor(Cursor::Pointer)
            .h_full()
            .flex_basis(0.0)
            .grow(1.0)
            .min_w(0.0)
            .gap(0.0)
            .items_center()
            .justify_center()
            .fill(if selected { body_fill } else { track_fill })
            .border_sides(borders, p.k.c.border_muted)
            .focus_ring(2.0, 0.0, p.k.c.border_focus)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| {
                let current = ui.settings.remote_transcription.backend;
                let already = match backend {
                    RemoteTranscriptionBackend::Opencode => matches!(
                        current,
                        RemoteTranscriptionBackend::Opencode
                            | RemoteTranscriptionBackend::OpencodeRemote
                    ),
                    other => current == other,
                };
                if already {
                    return;
                }
                let next = match backend {
                    RemoteTranscriptionBackend::Opencode => {
                        if ui.picker.remote.opencode_remote_preferred {
                            RemoteTranscriptionBackend::OpencodeRemote
                        } else {
                            RemoteTranscriptionBackend::Opencode
                        }
                    }
                    other => other,
                };
                ui.open = None;
                super::close_model_combo(ui);
                tx.settle();
                ui.update(|settings| {
                    settings.remote_transcription.backend = next;
                });
            });
        if !selected {
            tab = tab
                .hover_group_pointer()
                .hover(p.k.c.hover)
                .press(p.k.c.pressed);
            if index > 0 && index - 1 != active_index {
                tab = tab.child(
                    rune::el()
                        .key("divider")
                        .w(p.hair)
                        .h(14.0)
                        .fill(p.k.c.border_muted),
                );
            }
        }
        let mut label = text(label)
            .key("label")
            .font(if selected {
                p.k.ty.ui_medium
            } else {
                p.row_title()
            })
            .color(if selected { p.text() } else { p.muted() })
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .align(rune::Align::Center);
        if !selected {
            label = label.group_color(p.text());
        }
        bar = bar.child(tab.child(label));
    }
    bar
}

pub(in crate::rune_ui::picker) fn card(
    ui: &Ui,
    p: Paint,
    panel_width: f32,
    inset: f32,
    layer: &mut Vec<El>,
) -> El {
    let backend = ui.settings.remote_transcription.backend;
    let card_inner = (panel_width - 2.0 * inset - 2.0 * controls::METRICS.row_px).max(160.0);
    let max_trigger = (card_inner - 120.0).max(160.0);
    let max_menu = card_inner;
    let mut body_rows: Vec<El> = Vec::new();
    if crate::app_settings::backend_allowed_under(backend, crate::policy::Policy::current()) {
        match backend {
            RemoteTranscriptionBackend::Console => {
                body_rows.extend(console_rows::rows(ui, p, max_trigger, max_menu, layer));
            }
            RemoteTranscriptionBackend::Custom => {
                body_rows.extend(custom::rows(ui, p, card_inner, max_menu, layer));
            }
            RemoteTranscriptionBackend::Opencode | RemoteTranscriptionBackend::OpencodeRemote => {
                body_rows.extend(opencode::tab_rows(ui, p, max_trigger, max_menu, layer));
            }
        }
    } else {
        let key = match backend {
            RemoteTranscriptionBackend::Console => "console-locked",
            RemoteTranscriptionBackend::Custom => "custom-locked",
            RemoteTranscriptionBackend::Opencode | RemoteTranscriptionBackend::OpencodeRemote => {
                "opencode-locked"
            }
        };
        body_rows.push(locked_note(p, key));
    }

    let body_fill = if p.rows_v2 {
        p.k.c.layer_01
    } else {
        p.k.c.surface_base
    };
    let radius = if p.rows_v2 {
        p.k.radius.xl
    } else {
        p.k.radius.lg
    };
    let shell = rune::col()
        .key("remote-card")
        .role("group")
        .label(tr("Remote dictation"))
        .mx(inset)
        .mb(if inset == 0.0 { 0.0 } else { 12.0 })
        .min_w(0.0)
        .radius(radius)
        .clip_rounded(radius)
        .border(p.hair, p.k.c.border_muted)
        .fill(body_fill)
        .child(backend_tabs(p, backend, body_fill))
        .children(controls::stack(
            p,
            body_rows.into_iter().map(Into::into).collect(),
        ));
    rune::col().key("remote-dictation").min_w(0.0).child(shell)
}

/// Screenshot's indented sub-block inside `remote-dictation-group`, kept on
/// the card's right switch rail (`pr(METRICS.row_px)`).
fn screenshot_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let left = controls::METRICS.row_px + 16.0;
    let right = controls::METRICS.row_px;
    if !ui.platform.caps.remote_screenshot {
        return vec![
            row()
                .key("screenshot-unsupported-row")
                .pl(left)
                .pr(right)
                .py(10.0)
                .min_w(0.0)
                .child(
                    text(tr("Automatic screenshots are unavailable on Windows"))
                        .key("screenshot-unsupported")
                        .font(controls::DESCRIPTION)
                        .color(p.muted())
                        .wrap(),
                ),
        ];
    }
    let on = ui.settings.remote_transcription.include_screenshot;
    let toggle = controls::pressable_row(
        controls::setting_row(
            p,
            "remote-include-screenshot",
            tr("Screenshot"),
            Some(tr("Use a window screenshot as context for better accuracy")),
            controls::row_switch(p, on),
        ),
        on,
    )
    .pl(left)
    .pr(right)
    .on_press(|ui: &mut Ui| {
        toggle_screenshot_choice(ui);
        #[cfg(all(target_os = "macos", hex_capture))]
        if ui.settings.remote_transcription.include_screenshot {
            crate::rune_ui::screen_recording::request();
        }
    });
    let mut rows = vec![toggle];
    #[cfg(all(target_os = "macos", hex_capture))]
    if ui.settings.remote_transcription.include_screenshot
        && let Some(recording) =
            crate::rune_ui::screen_recording::row(ui, p, "remote-screen-recording")
    {
        rows.push(recording.pl(left));
    }
    if ui.platform.caps.os == Os::Linux && ui.platform.remote_screenshot_unsupported {
        rows.push(
            text(tr(
                "X11, Sway 1.12+ or compatible wlroots, and KDE only; GNOME and unknown desktops are unsupported",
            ))
            .key("screenshot-support")
            .font(controls::DESCRIPTION)
            .color(p.muted())
            .wrap()
            .pl(left)
            .pr(right)
            .pb(10.0),
        );
    }
    rows
}

/// Shared `Use remote for` section outside Card 1's tabs: Dictation with its
/// nested Screenshot block, and Annotate when Annotate itself is on.
pub(super) fn use_section(ui: &Ui, p: Paint) -> El {
    let use_for = &ui.settings.remote_transcription.use_for;
    let dictation_on = use_for.dictation;
    let show_screenshot = dictation_on && matches!(super::effective_caps(ui), Some((_, true)));
    let mut dictation_group =
        rune::col()
            .key("remote-dictation-group")
            .min_w(0.0)
            .child(controls::toggle_row(
                p,
                "remote-use-dictation",
                tr("Dictation"),
                Some(tr(
                    "Use this remote model for dictation. Turn off to use your local model.",
                )),
                dictation_on,
                |ui| {
                    ui.update(|settings| {
                        settings.remote_transcription.use_for.dictation =
                            !settings.remote_transcription.use_for.dictation;
                    });
                },
            ));
    if show_screenshot {
        dictation_group = dictation_group.children(screenshot_rows(ui, p));
    }
    let mut rows: Vec<controls::CardRow> = vec![dictation_group.into()];
    if super::show_annotate_toggle(ui) {
        rows.push(
            controls::toggle_row(
                p,
                "remote-use-annotate",
                tr("Annotate"),
                Some(tr(
                    "Use this remote model for Annotate voice notes. Turn off to use your local model.",
                )),
                use_for.annotate,
                |ui| {
                    ui.update(|settings| {
                        settings.remote_transcription.use_for.annotate =
                            !settings.remote_transcription.use_for.annotate;
                    });
                },
            )
            .into(),
        );
    }
    rune::col()
        .key("remote-use")
        .gap(controls::METRICS.label_gap)
        .min_w(0.0)
        .child(
            p.section_label(tr("Use remote for"))
                .mx(controls::METRICS.row_px),
        )
        .child(controls::card(p, "remote-use-card", rows))
}
