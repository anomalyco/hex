//! Labs › Screenshots' still-image options: what a shot is saved as, how
//! Retina shots are scaled, the timer and screen freeze, and how a window
//! shot is framed. These show on the Screenshots pane in dev builds, never on
//! the Labs card or a stable build.

use rune::{Align, Color, Cursor, El, Shadow, col, el, icon, row, text};
use rune_theme_opencode::icons::{CHECK_SMALL, CHEVRON_GRABBER_VERTICAL};

use crate::app_settings::{SCREENSHOT_TIMER_SECONDS, ScreenshotFormat};
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::Ui;
use crate::rune_ui::controls::{Paint, segmented, setting_row, toggle_row, value_button};
use crate::rune_ui::lists::inline_slider;

/// Each background choice card's width, matching OpenCode Desktop's mode cards.
const CARD_W: f32 = 128.0;
/// Space between background choice cards (4 pt scale).
const CARD_GAP: f32 = 12.0;
/// Inset around the preview inside the card's 1 pt border box (4 pt scale).
const PREVIEW_INSET: f32 = 8.0;
/// A preview choice's frame, filling the card inside its border and inset.
const PREVIEW_W: f32 = CARD_W - 2.0 - 2.0 * PREVIEW_INSET;
const PREVIEW_H: f32 = 60.0;
/// How far the centered label overlaps the preview's faded foot.
const PREVIEW_FADE_OVERLAP: f32 = 8.0;
/// The selected card's circular check badge and its inset from the top-right corner.
const CHECK_BADGE: f32 = 16.0;
const CHECK_INSET: f32 = 4.0;
/// The unselected preview's opacity so the chosen option reads at a glance while
/// wallpaper and checkerboard remain distinct.
const UNSELECTED_PREVIEW_OPACITY: f32 = 0.65;
/// The mini window drawn in each preview, centred horizontally and framed above
/// the bottom fade.
const WINDOW_W: f32 = 64.0;
const WINDOW_H: f32 = 34.0;
const WINDOW_X: f32 = (PREVIEW_W - WINDOW_W) / 2.0;
const WINDOW_Y: f32 = 8.0;
/// The slider's width beside its value, as recording's loudness slider is.
const SLIDER_W: f32 = 160.0;

/// A still screenshot's timing and freeze, for the Capture group.
pub(super) fn capture_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let still = &ui.settings.screenshots;
    vec![timer_row(p, still.timer_seconds), freeze_row(ui, p)]
}

/// What a still is saved as, and a JPEG's quality while JPEG is chosen.
pub(super) fn format_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let still = &ui.settings.screenshots;
    let selected = ScreenshotFormat::ALL
        .iter()
        .position(|format| *format == still.format)
        .unwrap_or(0);
    let format = segmented(
        p,
        "screenshot-format-control",
        &ScreenshotFormat::ALL.map(ScreenshotFormat::name),
        selected,
        |ui, index| {
            let format = ScreenshotFormat::ALL[index];
            if ui.settings.screenshots.format != format {
                ui.update(|settings| settings.screenshots.format = format);
            }
        },
    );
    let description = (still.format == ScreenshotFormat::Jpeg)
        .then(|| tr("JPEG files fill transparent areas with white"));
    let mut rows = vec![setting_row(
        p,
        "screenshot-format",
        tr("Format"),
        description,
        format,
    )];
    if still.format == ScreenshotFormat::Jpeg {
        rows.push(quality_row(ui, p));
    }
    rows
}

/// A still's pixel scale, what it is saved as, and a JPEG's quality while
/// JPEG is chosen.
#[allow(dead_code)]
pub(super) fn image_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let one_x = toggle_row(
        p,
        "screenshot-image-1x",
        tr("Scale Retina to 1x"),
        None,
        ui.settings.screenshots.image_1x,
        |ui| {
            ui.update(|settings| {
                settings.screenshots.image_1x = !settings.screenshots.image_1x;
            });
        },
    );
    let mut rows = vec![one_x];
    rows.extend(format_rows(ui, p));
    rows
}

/// How a window shot is framed: the wallpaper or a transparent cutout, the
/// space kept around the window, and its shadow.
pub(super) fn window_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let still = &ui.settings.screenshots;
    vec![
        background_row(ui, p),
        padding_row(ui, p, still.window_padding),
        toggle_row(
            p,
            "screenshot-window-shadow",
            tr("Window shadow"),
            None,
            still.window_shadow,
            |ui| {
                ui.update(|settings| {
                    settings.screenshots.window_shadow = !settings.screenshots.window_shadow;
                });
            },
        ),
    ]
}

fn timer_row(p: Paint, current: u32) -> El {
    let options: Vec<(String, String)> = SCREENSHOT_TIMER_SECONDS
        .iter()
        .map(|&seconds| (seconds.to_string(), timer_label(seconds)))
        .collect();
    let selected = current.to_string();
    let control = value_button(
        p,
        "screenshot-timer-control",
        tr("Timer delay"),
        &timer_label(current),
        &CHEVRON_GRABBER_VERTICAL,
        |_: &mut Ui| {},
    )
    .on_press(move |_: &mut Ui, tx: &mut rune::Tx| {
        let menu = rune::PopupMenu::picker(options.clone(), &selected);
        tx.popup_menu(
            menu,
            "screenshot-timer-control",
            |ui: &mut Ui, picked, _| {
                let Some(seconds) = picked
                    .and_then(|id| id.parse::<u32>().ok())
                    .filter(|seconds| SCREENSHOT_TIMER_SECONDS.contains(seconds))
                else {
                    return;
                };
                if ui.settings.screenshots.timer_seconds != seconds {
                    ui.update(|settings| settings.screenshots.timer_seconds = seconds);
                }
            },
        );
    });
    setting_row(
        p,
        "screenshot-timer",
        tr("Timer delay"),
        Some(tr("Optional in the capture picker; Off hides the button")),
        control,
    )
}

fn timer_label(seconds: u32) -> String {
    if seconds == 0 {
        tr("Off").to_owned()
    } else {
        tr_fill("{}s", &seconds.to_string())
    }
}

fn freeze_row(ui: &Ui, p: Paint) -> El {
    toggle_row(
        p,
        "screenshot-freeze-screen",
        tr("Freeze screen"),
        None,
        ui.settings.screenshots.freeze_screen,
        |ui| {
            ui.update(|settings| {
                settings.screenshots.freeze_screen = !settings.screenshots.freeze_screen;
            });
        },
    )
}

fn quality_row(ui: &Ui, p: Paint) -> El {
    let saved = ui.settings.screenshots.jpeg_quality.clamp(1, 100);
    let quality = ui.lab_store.jpeg_quality_drag.unwrap_or(saved);
    let control = inline_slider(
        p,
        "screenshot-jpeg-quality-slider",
        tr("Quality"),
        quality.saturating_sub(1) as f32 / 99.0,
        format!("{quality}%"),
        SLIDER_W,
        |ui, value, done| {
            let quality = (value * 99.0).round() as u32 + 1;
            ui.lab_store.jpeg_quality_drag = (!done).then_some(quality);
            if done && quality != ui.settings.screenshots.jpeg_quality {
                ui.update(|settings| settings.screenshots.jpeg_quality = quality);
            }
        },
    );
    setting_row(p, "screenshot-jpeg-quality", tr("Quality"), None, control)
}

fn background_row(ui: &Ui, p: Paint) -> El {
    let wallpaper = ui.settings.screenshots.window_wallpaper;
    let choices = row()
        .key("choices")
        .role("radiogroup")
        .label(tr("Background"))
        .gap(CARD_GAP)
        .items_stretch()
        .flex_wrap()
        .child(background_choice(
            p,
            "screenshot-window-wallpaper",
            tr("Wallpaper"),
            wallpaper,
            true,
            wallpaper_preview(p),
        ))
        .child(background_choice(
            p,
            "screenshot-window-transparent",
            tr("Transparent"),
            !wallpaper,
            false,
            transparent_preview(p),
        ));
    setting_row(
        p,
        "screenshot-window-background",
        tr("Background"),
        Some(tr("What shows behind the window")),
        choices,
    )
    .items_start()
}

fn background_choice(
    p: Paint,
    key: &'static str,
    label: &str,
    selected: bool,
    wallpaper: bool,
    preview: El,
) -> El {
    let c = &p.k.c;
    let radius = p.k.radius.lg;
    let place = |inner: El| {
        inner
            .pin(
                Some(PREVIEW_INSET),
                Some(PREVIEW_INSET),
                Some(PREVIEW_INSET),
                None,
            )
            .h(PREVIEW_H)
    };
    let clear = c.bg_base.alpha(0.0);
    let fade_end = (PREVIEW_H - PREVIEW_FADE_OVERLAP) / PREVIEW_H;
    let fade = place(el().key("fade")).linear_gradient(
        std::f32::consts::PI,
        [
            (0.0, clear),
            (0.58, clear),
            (fade_end, c.bg_base),
            (1.0, c.bg_base),
        ],
    );
    let preview_box = el()
        .key("preview-box")
        .w_full()
        .h(PREVIEW_INSET + PREVIEW_H - PREVIEW_FADE_OVERLAP)
        .a11y_hidden()
        .child(place(preview).opacity(if selected {
            1.0
        } else {
            UNSELECTED_PREVIEW_OPACITY
        }))
        .child(fade);
    let name = text(label.to_owned())
        .key("label")
        .font(p.k.ty.text_xsmall_medium)
        .color(if selected { c.text_base } else { c.text_muted })
        .group_color(c.text_base)
        .w_full()
        .shrink()
        .min_w(0.0)
        .align(Align::Center)
        .max_lines(2)
        .a11y_hidden();
    let body = col()
        .key("body")
        .w_full()
        .shrink()
        .min_w(0.0)
        .border(1.0, Color::TRANSPARENT)
        .border_layout()
        .clip_rounded(radius)
        .child(preview_box)
        .child(
            row()
                .key("name")
                .w_full()
                .px(8.0)
                .pb(8.0)
                .center()
                .child(name),
        );
    let ring = |ring_key: &'static str, color: Color, width: f32| {
        el().key(ring_key)
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(radius)
            .border(width, color)
    };
    el().key(key)
        .role("radio")
        .label(label)
        .checked(selected)
        .focusable(true)
        .focus_ring(2.0, 2.0, c.border_focus)
        .w(CARD_W)
        .items_stretch()
        .shrink()
        .min_w(0.0)
        .radius(radius)
        .fill(c.bg_base)
        .cursor(Cursor::Pointer)
        .hover_group()
        .on_press(move |ui: &mut Ui| {
            if ui.settings.screenshots.window_wallpaper != wallpaper {
                ui.update(|settings| settings.screenshots.window_wallpaper = wallpaper);
            }
        })
        .child(body)
        .children((!selected).then(|| ring("border", c.border_muted, 1.0).group_opacity(1.0, 0.0)))
        .children(
            (!selected).then(|| ring("hover-border", c.border_strong, 1.0).group_opacity(0.0, 1.0)),
        )
        .children(selected.then(|| ring("checked-border", c.border_strong, 2.0)))
        .children(selected.then(|| check_badge(p)))
}

fn check_badge(p: Paint) -> El {
    let c = &p.k.c;
    el().key("check")
        .pin(None, Some(CHECK_INSET), Some(CHECK_INSET), None)
        .size(CHECK_BADGE, CHECK_BADGE)
        .radius(p.k.radius.lg)
        .center()
        .fill(c.bg_accent)
        .box_shadow(Shadow {
            spread: 2.0,
            color: c.bg_base,
            ..Default::default()
        })
        .a11y_hidden()
        .child(icon(&CHECK_SMALL, CHECK_BADGE).color(c.text_contrast))
}

fn padding_row(ui: &Ui, p: Paint, saved: u32) -> El {
    let saved = saved.min(128);
    let padding = ui.lab_store.window_padding_drag.unwrap_or(saved);
    let control = inline_slider(
        p,
        "screenshot-window-padding-slider",
        tr("Padding"),
        padding as f32 / 128.0,
        tr_fill("{} pt", &padding.to_string()),
        SLIDER_W,
        |ui, value, done| {
            let points = (value * 128.0).round() as u32;
            ui.lab_store.window_padding_drag = (!done).then_some(points);
            if done && points != ui.settings.screenshots.window_padding {
                ui.update(|settings| settings.screenshots.window_padding = points);
            }
        },
    );
    setting_row(
        p,
        "screenshot-window-padding",
        tr("Padding"),
        Some(tr("Space around the window")),
        control,
    )
}

/// A wallpaper behind a white mini window, as a window shot keeps the
/// desktop.
fn wallpaper_preview(p: Paint) -> El {
    let c = &p.k.c;
    let top = p.k.alpha(c.bg_accent, 0.9);
    let bottom = p.k.alpha(c.text_accent, 0.45);
    preview_shell(
        p,
        "wallpaper-preview",
        el().key("wallpaper-bg")
            .size(PREVIEW_W, PREVIEW_H)
            .gradient(top, bottom),
        mini_window(p, "wallpaper"),
    )
}

/// A checkerboard behind the same white mini window, as a transparent
/// window shot has no desktop behind it.
fn transparent_preview(p: Paint) -> El {
    preview_shell(
        p,
        "transparent-preview",
        checkerboard(p),
        mini_window(p, "transparent"),
    )
}

fn preview_shell(p: Paint, key: &'static str, ground: El, window: El) -> El {
    let hair = p.hair.max(0.5);
    let top = [p.k.radius.sm, p.k.radius.sm, 0.0, 0.0];
    let frame = el()
        .key("preview-frame")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .corners(top)
        .border_sides([hair, hair, 0.0, hair], p.k.c.border_muted);
    el().key(key)
        .corners(top)
        .clip_corners(top)
        .child(ground)
        .child(window.absolute(WINDOW_X, WINDOW_Y))
        .child(frame)
        .a11y_hidden()
}

/// Ten by five squares in the theme's own two surface tones, the usual
/// transparency checker.
fn checkerboard(p: Paint) -> El {
    let c = &p.k.c;
    let cell_w = PREVIEW_W / 10.0;
    let cell_h = PREVIEW_H / 5.0;
    let mut board = col().key("checkerboard").size(PREVIEW_W, PREVIEW_H);
    for y in 0..5 {
        let mut line = row().key(format!("checker-row-{y}")).h(cell_h);
        for x in 0..10 {
            let fill = if (x + y) % 2 == 0 {
                c.bg_base
            } else {
                c.layer_03
            };
            line = line.child(
                el().key(format!("checker-{y}-{x}"))
                    .w(cell_w)
                    .h(cell_h)
                    .fill(fill),
            );
        }
        board = board.child(line);
    }
    board.a11y_hidden()
}

/// A small white window with a title bar and two content lines, centred in a
/// preview.
fn mini_window(p: Paint, scope: &str) -> El {
    let c = &p.k.c;
    let dot = |key: String| el().key(key).size(2.0, 2.0).radius(1.0).fill(c.icon_faint);
    let titlebar = row()
        .key(format!("{scope}-titlebar"))
        .w_full()
        .h(10.0)
        .px(4.0)
        .gap(2.0)
        .center_y()
        .fill(c.layer_03)
        .children((0..3).map(|index| dot(format!("{scope}-dot-{index}"))));
    let body = col()
        .key(format!("{scope}-body"))
        .grow(1.0)
        .padding(4.0)
        .gap(3.0)
        .child(
            el().key(format!("{scope}-line-0"))
                .w(32.0)
                .h(2.0)
                .radius(1.0)
                .fill(c.layer_04),
        )
        .child(
            el().key(format!("{scope}-line-1"))
                .w(20.0)
                .h(2.0)
                .radius(1.0)
                .fill(c.layer_04),
        );
    let window = col()
        .key(format!("{scope}-window"))
        .w(WINDOW_W)
        .h(WINDOW_H)
        .radius(p.k.radius.sm)
        .fill(c.white)
        .clip_rounded(p.k.radius.sm)
        .border(p.hair.max(0.5), p.k.alpha(c.black, 0.10))
        .child(titlebar)
        .child(body)
        .a11y_hidden();
    p.k.elevate(window, &p.k.elevation.raised)
}
