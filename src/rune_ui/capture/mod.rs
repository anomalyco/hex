//! Capture settings pane and the separate Annotate pane.

mod after_capture;
mod annotate;
pub(in crate::rune_ui) mod intro;
mod recording;
#[cfg(all(target_os = "macos", hex_capture))]
mod screenshots;
mod shortcuts;

use rune::{Cursor, El, row, text};
use rune_theme_opencode::icons::{CHEVRON_DOWN, CHEVRON_RIGHT};

#[cfg(hex_capture)]
use super::Pane;
use super::Ui;
use super::controls::{self, CardRow, METRICS, Paint, page};
#[cfg(not(target_os = "macos"))]
use super::scrawl;
#[cfg(hex_capture)]
use crate::desktop::i18n::tr;
use crate::policy::{Lock, Policy};

/// Matches `rows_v2::ROW_SPACING` (`py` 10 + `copy_py` 4) so wrapped row icons
/// sit level with the first line of the title.
#[cfg(all(target_os = "macos", hex_capture))]
const ROWS_V2_ICON_TOP: f32 = 10.0 + 4.0;
#[cfg(all(target_os = "macos", hex_capture))]
const CLASSIC_ICON_TOP: f32 = 10.0;

/// Disclosure state for the collapsible sections inside the Annotate and
/// Capture panes.
#[derive(Default)]
pub(in crate::rune_ui) struct Folds {
    #[cfg_attr(not(all(target_os = "macos", hex_capture)), allow(dead_code))]
    pub(in crate::rune_ui) direct_shortcuts: bool,
    #[cfg_attr(not(all(target_os = "macos", hex_capture)), allow(dead_code))]
    pub(in crate::rune_ui) picker_window: bool,
    pub(in crate::rune_ui) how_it_works: bool,
    pub(in crate::rune_ui) intro_reopened: bool,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(in crate::rune_ui) intro_mac_shortcuts: bool,
}

/// Whether the Capture pane shows its intro screen instead of settings.
pub(in crate::rune_ui) fn intro_shown(ui: &Ui) -> bool {
    ui.settings.capture_lab_on()
        && (!ui.settings.screenshots.intro_seen || ui.capture_folds.intro_reopened)
}

/// Closes the Capture intro screen and marks it seen when first dismissed.
pub(in crate::rune_ui) fn dismiss_intro(ui: &mut Ui) {
    ui.capture_folds.intro_reopened = false;
    ui.capture_folds.intro_mac_shortcuts = false;
    if !ui.settings.screenshots.intro_seen {
        ui.update(|s| s.screenshots.intro_seen = true);
    }
}

/// Trailing header action for Capture settings while the intro is closed.
pub(in crate::rune_ui) fn header_actions(ui: &Ui, p: Paint) -> Vec<El> {
    if intro_shown(ui) || !ui.settings.capture_lab_on() {
        return Vec::new();
    }
    let label = tr("Show intro");
    vec![controls::quiet_button(
        p,
        "capture-show-intro",
        label,
        label,
        |ui| ui.capture_folds.intro_reopened = true,
    )]
}

/// Whether the Annotate pane shows its setup screen instead of settings.
pub(in crate::rune_ui) fn annotate_setup_shown(ui: &Ui) -> bool {
    !ui.settings.capture.enabled && !Policy::current().locks(Lock::Annotate)
}

/// The Annotate pane: its switch, shortcut, retention, folder, transcriber,
/// and optional agent setup.
pub(in crate::rune_ui) fn annotate_pane(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    annotate::pane(ui, p, layer)
}

/// The Capture Lab card's row that opens its settings pane.
#[cfg(hex_capture)]
pub(in crate::rune_ui) fn lab_body(p: Paint) -> El {
    row()
        .key("capture-settings-row")
        .items_start()
        .child(super::lists::small_button(
            p,
            "open-capture-settings",
            tr("Open Capture settings"),
            |ui: &mut Ui, tx: &mut rune::Tx| ui.select_pane(Pane::Capture, tx),
        ))
}

/// The Capture pane: shortcuts, screenshots, screen recording, and what
/// happens after capture.
pub(in crate::rune_ui) fn pane(ui: &Ui, p: Paint, _layer: &mut Vec<El>) -> El {
    if intro_shown(ui) {
        return intro::view(ui, p);
    }
    let mut content = page(p, "content");
    #[cfg(all(target_os = "macos", hex_capture))]
    if ui.settings.screen_recording_on()
        && let Some(row) = super::screen_recording::row(ui, p, "capture-screen-recording")
    {
        content = content.child(options(p, vec![row]).key("permission"));
    }
    if let Some(section) = shortcuts::section(ui, p) {
        content = content.child(section);
    }
    #[cfg(all(target_os = "macos", hex_capture))]
    if ui.settings.labs.capture {
        content = content.child(screenshots::section(ui, p));
    }
    if ui.settings.screen_recording_on() {
        content = content.child(recording::section(ui, p));
    }
    if ui.settings.capture_lab_on()
        && let Some(section) = after_capture::section(ui, p)
    {
        content = content.child(section);
    }
    super::settings_body(p, "capture-settings-scroll", content)
}

/// Polls copied captures, the portable folder chooser (off macOS), and active
/// screen-recording state.
pub(in crate::rune_ui) fn poll(ui: &mut Ui) -> bool {
    #[cfg(not(target_os = "macos"))]
    let chosen = scrawl::folder::poll(ui);
    #[cfg(target_os = "macos")]
    let chosen = false;
    let mut changed = ui.captures.poll() | chosen | super::labs::recording::poll(ui);
    if crate::app_settings::screenshot_settings().intro_seen && !ui.settings.screenshots.intro_seen
    {
        ui.settings.screenshots.intro_seen = true;
        changed = true;
    }
    changed
}

/// Expands the fold containing `key` when navigating from settings search.
pub(in crate::rune_ui) fn open_fold_for_key(ui: &mut Ui, key: &str) {
    match key {
        "screenshot-area-shortcut"
        | "screenshot-window-shortcut"
        | "screenshot-screen-shortcut"
        | "screenshot-history-shortcut"
        | "capture-replay-shortcut"
        | "macos-screenshot-shortcuts" => {
            ui.capture_folds.direct_shortcuts = true;
        }
        "screenshot-timer"
        | "screenshot-freeze-screen"
        | "screenshot-toolbar"
        | "screenshot-cursor-info"
        | "screenshot-hide-desktop-icons"
        | "screenshot-window-background"
        | "screenshot-window-padding"
        | "screenshot-window-shadow" => {
            ui.capture_folds.picker_window = true;
        }
        "how-start" | "how-draw" | "how-stop" | "annotate-how-it-works" => {
            ui.capture_folds.how_it_works = true;
        }
        _ => {}
    }
}

/// A headingless settings card of rows, keyed by the caller.
pub(super) fn options(p: Paint, rows: Vec<impl Into<CardRow>>) -> El {
    controls::card(p, "options", rows)
}

/// Full-width clickable disclosure row placed at the bottom of a card.
pub(super) fn fold_row(
    p: Paint,
    key: &str,
    title: &str,
    summary: Option<&str>,
    open: bool,
    flip: impl Fn(&mut Ui) + 'static,
) -> El {
    let c = &p.k.c;
    let chevron = if open { &CHEVRON_DOWN } else { &CHEVRON_RIGHT };
    let radius = if p.rows_v2 {
        p.k.radius.xl
    } else {
        p.k.radius.lg
    };
    let corners = if open {
        [0.0; 4]
    } else {
        [0.0, 0.0, radius, radius]
    };
    let mut button = row()
        .key(key)
        .role("button")
        .label(title)
        .expanded(open)
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .w_full()
        .min_h(METRICS.row_h)
        .px(tune!(p, row_px, METRICS.row_px))
        .py(8.0)
        .gap(8.0)
        .center_y()
        .corners(corners)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .on_press(flip)
        .child(
            text(title)
                .key("title")
                .font(p.row_title())
                .color(p.muted())
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate()
                .a11y_hidden(),
        );
    if let Some(summary) = summary {
        button = button.a11y_value(summary).child(
            text(summary)
                .key("summary")
                .font(p.tabular(p.description()))
                .color(p.faint())
                .shrink()
                .min_w(0.0)
                .truncate()
                .a11y_hidden(),
        );
    }
    button.child(
        rune::icon(chevron, METRICS.icon)
            .key("chevron")
            .color(c.icon_muted)
            .a11y_hidden(),
    )
}

/// Leads an existing settings row with a line icon on the standard icon rail,
/// honoring `p.icons` and `p.icon_rows`.
#[cfg(all(target_os = "macos", hex_capture))]
pub(super) fn with_icon(p: Paint, glyph: &'static rune::Icon, described: bool, inner: El) -> El {
    let key = inner.key_ref().unwrap_or_default().to_owned();
    if !p.icons || p.icon_rows.is_some_and(|keeps| !keeps(&key)) {
        return inner;
    }
    let size = tune!(p, row_icon, METRICS.icon);
    let icon_lead = tune!(p, icon_lead, METRICS.icon_lead).max(size);
    let px = tune!(p, row_px, METRICS.row_px);
    let glyph = rune::icon(glyph, size)
        .key("icon")
        .color(p.k.c.icon_muted)
        .a11y_hidden();
    let (container, glyph) = if described {
        let top = if p.rows_v2 {
            ROWS_V2_ICON_TOP
        } else {
            CLASSIC_ICON_TOP
        };
        (
            row().items_start(),
            glyph.mt(top + (p.row_title().line_px() - size) / 2.0),
        )
    } else {
        (row().center_y(), glyph)
    };
    container
        .key(format!("{key}-row"))
        .px(px)
        .gap(icon_lead - size)
        .child(glyph)
        .child(inner.pl(0.0).pr(0.0).grow(1.0).shrink().min_w(0.0))
}

/// Indents a child row to the title rail beside an [`with_icon`] sibling while
/// row icons are shown.
#[cfg(all(target_os = "macos", hex_capture))]
pub(super) fn indent_if_icons(p: Paint, item: El) -> El {
    let key = item.key_ref().unwrap_or_default();
    if p.icons && p.icon_rows.is_none_or(|keeps| keeps(key)) {
        super::controls::nested(item)
    } else {
        item
    }
}

/// Appends `items` to `out`, prepending `glyph` to any row whose key is in
/// `keys`.
#[cfg(all(target_os = "macos", hex_capture))]
pub(super) fn push_iconed(
    out: &mut Vec<El>,
    p: Paint,
    items: Vec<El>,
    glyph: &'static rune::Icon,
    keys: &[&str],
) {
    out.extend(items.into_iter().map(|item| {
        if item.key_ref().is_some_and(|k| keys.contains(&k)) {
            with_icon(p, glyph, false, item)
        } else {
            item
        }
    }));
}
