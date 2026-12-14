//! Labs › Screenshots' still-image options: what a shot is saved as, how
//! Retina shots are scaled, the timer and screen freeze, and how a window
//! shot is framed. These show on the Screenshots pane in dev builds, never on
//! the Labs card or a stable build.

use rune::{Cursor, El, col, el, icon, row, text};
use rune_theme_opencode::icons::{CHECK, CHEVRON_GRABBER_VERTICAL};

use crate::app_settings::ScreenshotFormat;
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::Ui;
use crate::rune_ui::controls::{Paint, segmented, setting_row, toggle_row, value_button};
use crate::rune_ui::lists::inline_slider;

/// A preview choice's frame, the same size for both window backgrounds.
const PREVIEW_W: f32 = 116.0;
const PREVIEW_H: f32 = 64.0;
/// The mini window drawn in each preview, centred with room for its shadow.
const WINDOW_W: f32 = 68.0;
const WINDOW_H: f32 = 42.0;
const WINDOW_X: f32 = (PREVIEW_W - WINDOW_W) / 2.0;
const WINDOW_Y: f32 = (PREVIEW_H - WINDOW_H) / 2.0;
/// The slider's width beside its value, as recording's loudness slider is.
const SLIDER_W: f32 = 160.0;
/// A timer's presets, in seconds; a saved value between them is offered too.
const TIMERS: [u32; 7] = [0, 2, 5, 10, 20, 30, 60];

/// A still screenshot's timing and freeze, for the Capture group.
pub(super) fn capture_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let still = &ui.settings.screenshots;
    vec![timer_row(p, still.timer_seconds), freeze_row(ui, p)]
}

/// A still's pixel scale, what it is saved as, and a JPEG's quality while
/// JPEG is chosen.
pub(super) fn image_rows(ui: &Ui, p: Paint) -> Vec<El> {
    let still = &ui.settings.screenshots;
    let one_x = toggle_row(
        p,
        "screenshot-image-1x",
        tr("Scale Retina to 1x"),
        None,
        still.image_1x,
        |ui| {
            ui.update(|settings| {
                settings.screenshots.image_1x = !settings.screenshots.image_1x;
            });
        },
    );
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
    let mut rows = vec![
        one_x,
        setting_row(p, "screenshot-format", tr("Format"), description, format),
    ];
    if still.format == ScreenshotFormat::Jpeg {
        rows.push(quality_row(ui, p));
    }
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

fn timer_row(p: Paint, saved: u32) -> El {
    let current = saved.min(60);
    let mut seconds = TIMERS.to_vec();
    if !seconds.contains(&current) {
        seconds.push(current);
        seconds.sort_unstable();
    }
    let options: Vec<(String, String)> = seconds
        .iter()
        .map(|&seconds| (seconds.to_string(), timer_label(seconds)))
        .collect();
    let selected = current.to_string();
    let control = value_button(
        p,
        "screenshot-timer-control",
        tr("Timer"),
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
                let Some(seconds) = picked.and_then(|id| id.parse::<u32>().ok()) else {
                    return;
                };
                if ui.settings.screenshots.timer_seconds != seconds {
                    ui.update(|settings| settings.screenshots.timer_seconds = seconds.min(60));
                }
            },
        );
    });
    setting_row(p, "screenshot-timer", tr("Timer"), None, control)
}

fn timer_label(seconds: u32) -> String {
    if seconds == 0 {
        tr("Off").to_owned()
    } else {
        tr_fill("{}s", &seconds.to_string())
    }
}

fn freeze_row(ui: &Ui, p: Paint) -> El {
    let still = &ui.settings.screenshots;
    let description = (still.timer_seconds != 0)
        .then(|| tr("Not used while a timer is set; delayed shots take the live screen"));
    toggle_row(
        p,
        "screenshot-freeze-screen",
        tr("Freeze screen"),
        description,
        still.freeze_screen,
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
        .gap(12.0)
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
        None,
        choices,
    )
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
    let caption = row()
        .key("caption")
        .gap(4.0)
        .center_y()
        .child(
            text(label.to_owned())
                .key("label")
                .font(if selected { p.strong() } else { p.row_title() })
                .color(if selected { p.text() } else { p.muted() })
                .a11y_hidden(),
        )
        .children(selected.then(|| {
            icon(&CHECK, 12.0)
                .key("check")
                .color(p.accent())
                .a11y_hidden()
        }));
    col()
        .key(key)
        .role("radio")
        .label(label)
        .checked(selected)
        .focusable(true)
        .focus_ring(2.0, 2.0, c.border_focus)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .gap(6.0)
        .padding(6.0)
        .radius(p.k.radius.md)
        .fill(if selected { c.layer_02 } else { c.bg_base })
        .border(
            if selected { 1.5 } else { p.hair.max(0.5) },
            if selected {
                c.border_focus
            } else {
                c.border_weak
            },
        )
        .on_press(move |ui: &mut Ui| {
            if ui.settings.screenshots.window_wallpaper != wallpaper {
                ui.update(|settings| settings.screenshots.window_wallpaper = wallpaper);
            }
        })
        .child(preview)
        .child(caption)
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
    preview_shell(p, "wallpaper-preview")
        .gradient(top, bottom)
        .child(mini_window(p, "wallpaper").absolute(WINDOW_X, WINDOW_Y))
        .a11y_hidden()
}

/// A checkerboard behind the same white mini window, as a transparent
/// window shot has no desktop behind it.
fn transparent_preview(p: Paint) -> El {
    preview_shell(p, "transparent-preview")
        .child(checkerboard(p))
        .child(mini_window(p, "transparent").absolute(WINDOW_X, WINDOW_Y))
        .a11y_hidden()
}

fn preview_shell(p: Paint, key: &'static str) -> El {
    el().key(key)
        .size(PREVIEW_W, PREVIEW_H)
        .radius(p.k.radius.sm)
        .clip_rounded(p.k.radius.sm)
        .border(p.hair.max(0.5), p.k.c.border_weak)
}

/// Eight by four 14.5 by 16 pt squares, the usual transparency checker in
/// the theme's own two surface tones.
fn checkerboard(p: Paint) -> El {
    let c = &p.k.c;
    let cell_w = PREVIEW_W / 8.0;
    let cell_h = PREVIEW_H / 4.0;
    let mut board = col().key("checkerboard").size(PREVIEW_W, PREVIEW_H);
    for y in 0..4 {
        let mut line = row().key(format!("checker-row-{y}")).h(cell_h);
        for x in 0..8 {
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
        .h(11.0)
        .px(4.0)
        .gap(2.0)
        .center_y()
        .fill(c.layer_03)
        .children((0..3).map(|index| dot(format!("{scope}-dot-{index}"))));
    let body = col()
        .key(format!("{scope}-body"))
        .grow(1.0)
        .padding(6.0)
        .gap(3.0)
        .child(
            el().key(format!("{scope}-line-0"))
                .w(34.0)
                .h(2.0)
                .radius(1.0)
                .fill(c.layer_04),
        )
        .child(
            el().key(format!("{scope}-line-1"))
                .w(22.0)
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
