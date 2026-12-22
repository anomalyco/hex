//! The After capture section of the unified Capture settings pane: the
//! two-column action matrix (in dev builds) plus shared footer settings.

use rune::{Cursor, El, col, el, row, text};

use super::super::Ui;
use super::super::controls::{self, CardRow, METRICS, Paint, note, stack, toggle_row};
#[cfg(not(all(target_os = "macos", hex_capture)))]
use super::super::controls::{folder_label, icon_row};
use super::super::icons::FOLDER;
#[cfg(all(target_os = "macos", hex_capture))]
use super::super::icons::{CLOCK, CORNER};
#[cfg(not(all(target_os = "macos", hex_capture)))]
use super::super::labs::recording;
#[cfg(all(target_os = "macos", hex_capture))]
use super::super::{labs::screenshots, scrawl};
#[cfg(all(target_os = "macos", hex_capture))]
use super::{indent_if_icons, push_iconed, with_icon};
#[cfg(all(target_os = "macos", hex_capture))]
use crate::app_settings::ScreenshotDestination as Dest;
use crate::app_settings::ScreenshotSettings;
use crate::desktop::i18n::tr;

/// Fixed width for each centered checkbox column in the action matrix.
const COL_W: f32 = 88.0;
const CHECK_BOX: f32 = 16.0;
const CHECK_HIT: f32 = 28.0;
const CHECK_MARK: f32 = 12.0;

#[derive(Clone, Copy)]
struct Columns {
    still: bool,
    rec: bool,
    #[cfg_attr(not(all(target_os = "macos", hex_capture)), allow(dead_code))]
    mac_rec: bool,
}

impl Columns {
    fn still(&self, key: &'static str, on: bool, action: Action) -> Option<Cell> {
        self.still.then_some(Cell::Check(key, on, false, action))
    }

    fn rec(&self, key: &'static str, on: bool, action: Action) -> Option<Cell> {
        self.rec.then_some(Cell::Check(key, on, false, action))
    }

    #[cfg(all(target_os = "macos", hex_capture))]
    fn mac_rec(&self, key: &'static str, on: bool, action: Action) -> Option<Cell> {
        if self.mac_rec {
            Some(Cell::Check(key, on, false, action))
        } else {
            self.rec.then_some(Cell::Dash)
        }
    }
}

#[derive(Clone, Copy)]
enum Cell {
    Check(&'static str, bool, bool, Action),
    #[cfg_attr(not(all(target_os = "macos", hex_capture)), allow(dead_code))]
    Dash,
}

#[derive(Clone, Copy)]
#[cfg_attr(not(all(target_os = "macos", hex_capture)), allow(dead_code))]
enum Action {
    StillQuick,
    StillMarkup,
    StillPin,
    StillCopy,
    StillSave,
    Still1x,
    RecQuick,
    RecEditor,
    Rec1x,
    RecCopy,
    RecSave,
}

pub(super) fn section(ui: &Ui, p: Paint) -> Option<El> {
    let dev = crate::dev_build::is_dev_build();
    let rec = ui.settings.screen_recording_on() && dev;
    let mac = cfg!(all(target_os = "macos", hex_capture));
    let cols = Columns {
        still: mac && ui.settings.labs.screenshots && dev,
        rec,
        mac_rec: mac && rec && ui.platform.caps.recording_options,
    };
    let has_matrix = cols.still || cols.rec;
    let mut rows: Vec<CardRow> = Vec::new();
    if has_matrix {
        push_matrix(ui, p, cols, &mut rows);
    }
    let footer = footer_rows(ui, p, dev);
    if !footer.is_empty() {
        if has_matrix {
            let label = tr("Files, cards & overlays");
            rows.push(sub_group(p, "after-footer", label, footer));
        } else {
            rows.extend(footer.into_iter().map(Into::into));
        }
    }
    (!rows.is_empty()).then(|| controls::section(p, "after-capture", tr("After capture"), rows))
}

fn push_matrix(ui: &Ui, p: Paint, cols: Columns, rows: &mut Vec<CardRow>) {
    rows.push(matrix_header(p, cols).into());
    #[cfg(all(target_os = "macos", hex_capture))]
    if cols.still || cols.mac_rec {
        let items = review_rows(ui, p, cols);
        rows.push(sub_group(p, "matrix-review", tr("Review"), items));
    }
    let deliver = deliver_rows(ui, p, cols);
    rows.push(sub_group(
        p,
        "matrix-deliver",
        tr("Deliver & keep"),
        deliver,
    ));
    #[cfg(all(target_os = "macos", hex_capture))]
    if cols.still || cols.mac_rec {
        let items = scale_rows(ui, p, cols);
        rows.push(sub_group(p, "matrix-scale", tr("Scale"), items));
    }
    #[cfg(all(target_os = "macos", hex_capture))]
    if screenshots::output_error_still(ui) || screenshots::output_error_movie(ui) {
        let msg = tr("Keep at least one action enabled");
        rows.push(note("output-error", msg, p.danger()).into());
    }
}

fn col_header(p: Paint, key: &'static str, label: &str) -> El {
    row()
        .key(key)
        .w(COL_W)
        .min_w(COL_W)
        .center()
        .child(text(label).font(p.k.ty.small_medium).color(p.faint()))
}

fn matrix_header(p: Paint, cols: Columns) -> El {
    let still = cols
        .still
        .then(|| col_header(p, "col-still", tr("Screenshot")));
    let rec = cols.rec.then(|| col_header(p, "col-rec", tr("Recording")));
    row()
        .key("matrix-header")
        .min_h(METRICS.row_h_compact)
        .px(tune!(p, row_px, METRICS.row_px))
        .pt(12.0)
        .pb(4.0)
        .gap(8.0)
        .center_y()
        .child(
            text(tr("Action"))
                .key("col-action")
                .font(p.k.ty.small_medium)
                .color(p.faint())
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children(still)
        .children(rec)
}

#[cfg(all(target_os = "macos", hex_capture))]
fn review_rows(ui: &Ui, p: Paint, c: Columns) -> Vec<El> {
    use Action as A;
    let s = &ui.settings.screenshots;
    let (_, _, quick, dest) = still_values(s);
    let m = |k, t, a, b| matrix_row(p, k, t, None, a, b);
    let (s_dash, r_dash) = (c.still.then_some(Cell::Dash), c.rec.then_some(Cell::Dash));
    let mut items = vec![m(
        "matrix-quick-access",
        tr("Show quick-access card"),
        c.still("matrix-still-quick-access", quick, A::StillQuick),
        c.mac_rec(
            "matrix-rec-quick-access",
            s.record_quick_access,
            A::RecQuick,
        ),
    )];
    if c.still {
        let a = c.still("matrix-still-markup", dest == Dest::Markup, A::StillMarkup);
        items.push(m("matrix-markup", tr("Open Markup"), a, r_dash));
    }
    if c.mac_rec {
        let b = c.mac_rec("matrix-rec-editor", s.record_open_editor, A::RecEditor);
        items.push(m("matrix-editor", tr("Open video editor"), s_dash, b));
    }
    if c.still {
        let a = c.still("matrix-still-pin", dest == Dest::Pin, A::StillPin);
        items.push(m("matrix-pin", tr("Pin to the screen"), a, r_dash));
    }
    items
}

fn deliver_rows(ui: &Ui, p: Paint, c: Columns) -> Vec<El> {
    use Action as A;
    let s = &ui.settings.screenshots;
    let m = |k, t, a, b| matrix_row(p, k, t, None, a, b);
    #[cfg(all(target_os = "macos", hex_capture))]
    let (save_on, copy_on, _, _) = still_values(s);
    #[cfg(not(all(target_os = "macos", hex_capture)))]
    let (save_on, copy_on) = (false, false);
    let lock = !ui.platform.caps.recording_options && s.record_save_file;
    let r_save = c.rec.then_some(Cell::Check(
        "matrix-rec-save",
        s.record_save_file,
        lock,
        A::RecSave,
    ));
    vec![
        m(
            "matrix-copy",
            tr("Copy file"),
            c.still("matrix-still-copy", copy_on, A::StillCopy),
            c.rec("matrix-rec-copy", s.record_copy_file, A::RecCopy),
        ),
        m(
            "matrix-save",
            tr("Save file"),
            c.still("matrix-still-save", save_on, A::StillSave),
            r_save,
        ),
    ]
}

#[cfg(all(target_os = "macos", hex_capture))]
fn scale_rows(ui: &Ui, p: Paint, c: Columns) -> Vec<El> {
    let s = &ui.settings.screenshots;
    vec![matrix_row(
        p,
        "matrix-1x",
        tr("Scale Retina to 1x"),
        Some(tr("Quarter the pixels on Retina displays")),
        c.still("matrix-still-1x", s.image_1x, Action::Still1x),
        c.mac_rec("matrix-rec-1x", s.scale_to_1x, Action::Rec1x),
    )]
}

fn sub_group(p: Paint, key: &'static str, label: &str, items: Vec<El>) -> CardRow {
    col()
        .key(key)
        .child(
            text(label)
                .key("group-label")
                .font(p.k.ty.small_medium)
                .color(p.faint())
                .px(tune!(p, row_px, METRICS.row_px))
                .pt(12.0)
                .pb(4.0),
        )
        .children(stack(p, items.into_iter().map(Into::into).collect()))
        .into()
}

fn matrix_row(
    p: Paint,
    key: &'static str,
    title: &str,
    subtitle: Option<&str>,
    still: Option<Cell>,
    rec: Option<Cell>,
) -> El {
    let described = subtitle.is_some();
    let label = text(title)
        .key("label")
        .font(p.row_title())
        .color(p.text())
        .wrap();
    let copy = col()
        .key("copy")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .pb(if described { METRICS.copy_tail } else { 0.0 })
        .child(label)
        .children(subtitle.map(|line| {
            text(line)
                .key("description")
                .font(p.k.ty.text_xsmall)
                .color(p.muted())
                .wrap()
        }));
    let min_h = if described {
        METRICS.row_h_described
    } else {
        METRICS.row_h
    };
    row()
        .key(key)
        .min_h(min_h)
        .px(tune!(p, row_px, METRICS.row_px))
        .py(if described { 8.0 } else { 4.0 })
        .gap(8.0)
        .center_y()
        .child(copy)
        .children(still.map(|cell| cell_el(p, title, tr("Screenshot"), "still", cell)))
        .children(rec.map(|cell| cell_el(p, title, tr("Recording"), "rec", cell)))
}

fn cell_el(p: Paint, action: &str, column: &str, col_key: &str, cell: Cell) -> El {
    let slot = row().w(COL_W).min_w(COL_W).center();
    match cell {
        Cell::Check(key, on, disabled, act) => slot.key(format!("{key}-cell")).child(
            matrix_checkbox(p, key, format!("{action}, {column}"), on, disabled, act),
        ),
        Cell::Dash => slot
            .key(format!("dash-{col_key}"))
            .a11y_hidden()
            .child(text("—").font(p.description()).color(p.faint())),
    }
}

fn matrix_checkbox(
    p: Paint,
    key: &'static str,
    label: String,
    on: bool,
    disabled: bool,
    act: Action,
) -> El {
    let c = &p.k.c;
    let frame = el()
        .key("box")
        .size(CHECK_BOX, CHECK_BOX)
        .radius(p.k.radius.sm)
        .center()
        .a11y_hidden();
    let frame = if on {
        frame.fill(c.bg_accent).border(p.hair, c.bg_accent).child(
            rune::icon(p.k.glyph.check_small, CHECK_MARK)
                .key("mark")
                .color(c.text_contrast)
                .a11y_hidden(),
        )
    } else {
        frame.fill(c.bg_base).border(1.0, c.border_strong)
    };
    let hit = el()
        .key(key)
        .role("checkbox")
        .checked(on)
        .label(label)
        .size(CHECK_HIT, CHECK_HIT)
        .radius(p.k.radius.sm)
        .center()
        .child(frame);
    if disabled {
        hit.disabled(true).opacity(0.45).cursor(Cursor::Default)
    } else {
        hit.focusable(true)
            .focus_ring(2.0, 2.0, c.border_focus)
            .cursor(Cursor::Pointer)
            .hover(c.hover)
            .press(c.pressed)
            .on_press(move |ui: &mut Ui| apply(ui, act))
    }
}

fn footer_rows(ui: &Ui, p: Paint, dev: bool) -> Vec<El> {
    let s = &ui.settings.screenshots;
    let rec_on = ui.settings.screen_recording_on();
    let mut footer = Vec::new();
    if !dev && !ui.platform.caps.recording_options && rec_on && !s.record_save_file {
        footer.push(toggle_row(
            p,
            "record-save-file",
            tr("Save file"),
            None,
            false,
            |ui| {
                ui.update(|settings| settings.screenshots.record_save_file = true);
            },
        ));
    }
    #[cfg(all(target_os = "macos", hex_capture))]
    {
        let mac_rec = rec_on && ui.platform.caps.recording_options;
        let show_folder = (ui.settings.labs.screenshots && (!dev || (!s.copy_only && s.save_file)))
            || (rec_on && (!dev || !ui.platform.caps.recording_options || s.record_save_file));
        if show_folder {
            let items = screenshots::folder_section_rows(ui, p);
            push_iconed(
                &mut footer,
                p,
                items,
                &FOLDER,
                &["screenshot-folder", "record-folder"],
            );
        }
        let show_quick = dev
            && ((ui.settings.labs.screenshots && !s.copy_only && s.quick_access)
                || (mac_rec && s.record_quick_access));
        if show_quick {
            footer.push(with_icon(p, &CORNER, false, screenshots::corner_row(ui, p)));
            footer.push(indent_if_icons(p, screenshots::stack_order_row(ui, p)));
            footer.push(indent_if_icons(p, screenshots::auto_close_row(ui, p)));
            footer.push(indent_if_icons(p, screenshots::confirm_delete_row(ui, p)));
        }
        if dev && ui.settings.labs.screenshots && !s.copy_only {
            let items = screenshots::history_rows(ui, p);
            push_iconed(
                &mut footer,
                p,
                items,
                &CLOCK,
                &["screenshot-history-enabled"],
            );
        }
        if ui.settings.capture.enabled || ui.settings.labs.screenshots || rec_on {
            footer.push(scrawl::recordings_row(ui, p));
        }
    }
    #[cfg(not(all(target_os = "macos", hex_capture)))]
    if rec_on {
        let folder = s.folder();
        let controls = recording::folder_controls(p, &folder_label(&folder), folder, false);
        footer.push(icon_row(
            p,
            "record-folder",
            &FOLDER,
            tr("Saves to"),
            None,
            controls,
        ));
        if let Some(error) = recording::folder_error(ui) {
            footer.push(note("recording-folder-error", error, p.danger()));
        }
    }
    footer
}

#[cfg(all(target_os = "macos", hex_capture))]
fn expand_copy_only(s: &mut ScreenshotSettings) {
    if s.copy_only {
        s.copy_only = false;
        s.save_file = false;
        s.copy_file = true;
        s.quick_access = false;
        s.destination = Dest::None;
    }
}

#[cfg(all(target_os = "macos", hex_capture))]
fn mutate_still(ui: &mut Ui, change: impl FnOnce(&mut ScreenshotSettings)) {
    mutate_output(ui, true, |s| {
        expand_copy_only(s);
        change(s);
    });
}

#[cfg(all(target_os = "macos", hex_capture))]
fn mutate_movie(ui: &mut Ui, change: impl FnOnce(&mut ScreenshotSettings)) {
    mutate_output(ui, false, change);
}

#[cfg(all(target_os = "macos", hex_capture))]
fn mutate_output(ui: &mut Ui, still: bool, change: impl FnOnce(&mut ScreenshotSettings)) {
    let mut s = ui.settings.screenshots.clone();
    change(&mut s);
    let usable = if still {
        s.save_file || s.copy_file || s.quick_access || s.destination != Dest::None
    } else {
        s.record_save_file || s.record_copy_file || s.record_quick_access || s.record_open_editor
    };
    if still {
        screenshots::set_still_output_error(ui, !usable);
    } else {
        screenshots::set_movie_output_error(ui, !usable);
    }
    if usable {
        let _ = ui.update(|settings| settings.screenshots = s);
    }
}

fn update_shots(ui: &mut Ui, f: impl FnOnce(&mut ScreenshotSettings)) {
    let _ = ui.update(|s| f(&mut s.screenshots));
}

#[cfg(all(target_os = "macos", hex_capture))]
fn still_values(s: &ScreenshotSettings) -> (bool, bool, bool, Dest) {
    if s.copy_only {
        (false, true, false, Dest::None)
    } else {
        (s.save_file, s.copy_file, s.quick_access, s.destination)
    }
}

#[cfg(all(target_os = "macos", hex_capture))]
fn toggle_dest(ui: &mut Ui, target: Dest) {
    mutate_still(ui, |s| {
        s.destination = if s.destination == target {
            Dest::None
        } else {
            target
        };
    });
}

#[cfg(all(target_os = "macos", hex_capture))]
fn apply(ui: &mut Ui, action: Action) {
    use Action as A;
    let rec_opts = ui.platform.caps.recording_options;
    match action {
        A::StillQuick => mutate_still(ui, |s| s.quick_access ^= true),
        A::StillMarkup => toggle_dest(ui, Dest::Markup),
        A::StillPin => toggle_dest(ui, Dest::Pin),
        A::StillCopy => mutate_still(ui, |s| s.copy_file ^= true),
        A::StillSave => mutate_still(ui, |s| s.save_file ^= true),
        A::Still1x => update_shots(ui, |s| s.image_1x ^= true),
        A::RecQuick => mutate_movie(ui, |s| s.record_quick_access ^= true),
        A::RecEditor => mutate_movie(ui, |s| s.record_open_editor ^= true),
        A::Rec1x => update_shots(ui, |s| s.scale_to_1x ^= true),
        A::RecCopy if rec_opts => mutate_movie(ui, |s| s.record_copy_file ^= true),
        A::RecCopy => update_shots(ui, |s| s.record_copy_file ^= true),
        A::RecSave if rec_opts => mutate_movie(ui, |s| s.record_save_file ^= true),
        A::RecSave => update_shots(ui, |s| s.record_save_file = true),
    }
}

#[cfg(not(all(target_os = "macos", hex_capture)))]
fn apply(ui: &mut Ui, action: Action) {
    match action {
        Action::RecCopy => update_shots(ui, |s| s.record_copy_file ^= true),
        Action::RecSave => update_shots(ui, |s| s.record_save_file = true),
        _ => {}
    }
}

#[cfg(all(test, target_os = "macos", hex_capture))]
mod tests {
    use super::*;
    use crate::rune_ui::accessibility_tests::runtime;

    #[test]
    fn copy_only_hides_still_footer_rows_including_history() {
        let mut rt = runtime("mac-screenshots");
        rt.update(|ui, _| {
            ui.settings.labs.screenshots = true;
            ui.settings.screenshots.copy_only = true;
        });
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        for key in [
            "screenshot-folder",
            "screenshot-corner",
            "screenshot-history-enabled",
        ] {
            assert!(rt.find(key).is_none(), "{key}");
        }
    }

    #[test]
    fn enabling_save_leaves_copy_only_with_both_actions() {
        let mut s = ScreenshotSettings {
            copy_only: true,
            save_file: false,
            copy_file: true,
            quick_access: false,
            destination: Dest::None,
            ..Default::default()
        };
        assert_eq!(still_values(&s), (false, true, false, Dest::None));
        // The Save checkbox expands copy-only, then toggles save_file on.
        expand_copy_only(&mut s);
        assert!(!s.copy_only && !s.save_file && s.copy_file);
        s.save_file ^= true;
        assert_eq!(still_values(&s), (true, true, false, Dest::None));
    }
}
