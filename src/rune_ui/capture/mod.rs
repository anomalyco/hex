//! Unified Capture settings pane (`Flow · Calm folds`): Shortcuts,
//! Screenshots, Screen recording, After capture, and Annotate.

mod after_capture;
mod annotate;
mod recording;
#[cfg(all(target_os = "macos", hex_capture))]
mod screenshots;
mod shortcuts;

use rune::{Cursor, El, Tx, row, text};
use rune_theme_opencode::icons::{CHEVRON_DOWN, CHEVRON_RIGHT};

#[cfg(not(target_os = "macos"))]
use super::Pane;
use super::Ui;
#[cfg(all(target_os = "macos", hex_capture))]
use super::controls::card;
#[cfg(not(target_os = "macos"))]
use super::controls::segmented_tx;
use super::controls::{METRICS, Paint, page};
#[cfg(all(target_os = "macos", hex_capture))]
use super::platform::ScrawlView;
use super::scrawl::{self, View};
#[cfg(not(target_os = "macos"))]
use crate::desktop::i18n::tr;
use crate::policy::{Lock, Policy};

/// Matches `rows_v2::ROW_SPACING` (`py` 10 + `copy_py` 4) so wrapped row icons
/// sit level with the first line of the title.
#[cfg(all(target_os = "macos", hex_capture))]
const ROWS_V2_ICON_TOP: f32 = 10.0 + 4.0;
#[cfg(all(target_os = "macos", hex_capture))]
const CLASSIC_ICON_TOP: f32 = 10.0;

/// Disclosure state for the collapsible sections inside the Capture pane.
#[derive(Default)]
pub(in crate::rune_ui) struct Folds {
    #[cfg_attr(not(all(target_os = "macos", hex_capture)), allow(dead_code))]
    pub(in crate::rune_ui) direct_shortcuts: bool,
    #[cfg_attr(not(all(target_os = "macos", hex_capture)), allow(dead_code))]
    pub(in crate::rune_ui) picker_window: bool,
    pub(in crate::rune_ui) how_it_works: bool,
}

/// Whether any capture capability is active (and on non-macOS, its list tab is
/// reachable beside Settings).
pub(in crate::rune_ui) fn has_list(ui: &Ui) -> bool {
    ui.settings.capture.enabled || ui.settings.labs.screenshots || ui.settings.screen_recording_on()
}

/// Whether the pane shows the Annotate setup screen instead of settings.
pub(in crate::rune_ui) fn setup_shown(ui: &Ui) -> bool {
    !has_list(ui) && !Policy::current().locks(Lock::Annotate)
}

/// The pane header's view switch. Unified History owns the list on macOS.
#[cfg(target_os = "macos")]
pub(in crate::rune_ui) fn view_switch(_ui: &Ui, _p: Paint) -> Option<El> {
    None
}

/// The pane header's `Annotations | Settings` (or `Captures | Settings`) switch
/// on Linux and Windows.
#[cfg(not(target_os = "macos"))]
pub(in crate::rune_ui) fn view_switch(ui: &Ui, p: Paint) -> Option<El> {
    if !has_list(ui) {
        return None;
    }
    let list_label = if ui.settings.labs.screenshots || ui.settings.screen_recording_on() {
        tr("Captures")
    } else {
        tr("Annotations")
    };
    let views = [list_label, tr("Settings")];
    let selected = match ui.captures.view {
        View::Annotations => 0,
        View::Settings => 1,
    };
    Some(segmented_tx(
        p,
        "capture-view",
        &views,
        selected,
        |ui: &mut Ui, index: usize, tx: &mut Tx| {
            let view = if index == 0 {
                View::Annotations
            } else {
                View::Settings
            };
            select_view(ui, view, tx);
        },
    ))
}

/// Header actions beside the view switch (none on macOS).
#[cfg(target_os = "macos")]
pub(in crate::rune_ui) fn header_actions(_ui: &Ui, _p: Paint) -> Vec<El> {
    Vec::new()
}

/// Header actions beside the view switch: list search while viewing captures.
#[cfg(not(target_os = "macos"))]
pub(in crate::rune_ui) fn header_actions(ui: &Ui, p: Paint) -> Vec<El> {
    if has_list(ui) && ui.captures.view == View::Annotations {
        super::captures::search_field(ui, p).into_iter().collect()
    } else {
        Vec::new()
    }
}

pub(in crate::rune_ui) fn select_view(ui: &mut Ui, view: View, tx: &mut Tx) {
    if ui.captures.view != view {
        tx.settle();
        ui.leave_pane();
        ui.captures.view = view;
    }
}

/// Polls the captures list (while visible off macOS), the portable folder
/// chooser, and active screen-recording state.
pub(in crate::rune_ui) fn poll(ui: &mut Ui) -> bool {
    #[cfg(not(target_os = "macos"))]
    let visible = ui.pane == Pane::Capture
        && ui.captures.view == View::Annotations
        && has_list(ui)
        && !ui.labs_open;
    #[cfg(target_os = "macos")]
    let visible = false;
    #[cfg(not(target_os = "macos"))]
    let chosen = scrawl::folder::poll(ui);
    #[cfg(target_os = "macos")]
    let chosen = false;
    ui.captures.poll(visible) | chosen | super::labs::recording::poll(ui)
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

pub(in crate::rune_ui) fn pane(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    #[cfg(not(target_os = "macos"))]
    if has_list(ui) && ui.captures.view == View::Annotations {
        return super::captures::pane(ui, p);
    }
    let view = ui.platform.scrawl.clone().unwrap_or_default();
    if setup_shown(ui) {
        return scrawl::setup::setup(ui, p, &view);
    }
    let mut content = page(p, "content");
    #[cfg(all(target_os = "macos", hex_capture))]
    if let Some(permission) = top_permission_row(ui, p, &view) {
        content = content.child(card(p, "permission", vec![permission]));
    }
    if view.scrawl_running {
        content = content.child(scrawl::scrawl_running(p, &view));
    }
    if let Some(section) = shortcuts::section(ui, p) {
        content = content.child(section);
    }
    #[cfg(all(target_os = "macos", hex_capture))]
    if ui.settings.labs.screenshots && crate::dev_build::is_dev_build() {
        content = content.child(screenshots::section(ui, p));
    }
    if ui.settings.screen_recording_on() {
        content = content.child(recording::section(ui, p));
    }
    if show_after_capture(ui)
        && let Some(section) = after_capture::section(ui, p)
    {
        content = content.child(section);
    }
    content = content.child(annotate::section(ui, p, &view, layer));
    if ui.settings.capture.enabled && ui.settings.labs.annotate_agent_install {
        content = content.child(scrawl::agents_section(ui, p));
    }
    super::settings_body(p, "capture-settings-scroll", content)
}

fn show_after_capture(ui: &Ui) -> bool {
    (cfg!(target_os = "macos") && ui.settings.labs.screenshots)
        || ui.settings.screen_recording_on()
        || (cfg!(target_os = "macos") && ui.settings.capture.enabled)
}

#[cfg(all(target_os = "macos", hex_capture))]
fn top_permission_row(ui: &Ui, p: Paint, view: &ScrawlView) -> Option<El> {
    if ui.settings.capture.enabled {
        // `scrawl::screen_recording_row` nests under the Annotate icon row;
        // reset its left inset in this standalone top card.
        scrawl::screen_recording_row(ui, p, view)
            .map(|item| item.pl(tune!(p, row_px, METRICS.row_px)))
    } else if ui.settings.labs.screenshots || ui.settings.screen_recording_on() {
        super::screen_recording::row(ui, p, "capture-screen-recording")
    } else {
        None
    }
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
