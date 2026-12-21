//! Controller-side selection validation, clamping, and “nearest valid”
//! recovery used before Start, on host environment updates, and when a
//! confirmed Discard returns to setup. Views own drags, resize handles, and
//! field editing; the controller still validates every committed action.

use crate::app_settings::RecordKind;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudDisplay, HudSelection, HudWindow, MIN_SELECTION_SIDE,
};

use super::state::HudEnvironment;

fn finite_rect([x, y, width, height]: [f32; 4]) -> bool {
    x.is_finite()
        && y.is_finite()
        && width.is_finite()
        && height.is_finite()
        && width > 0.0
        && height > 0.0
}

fn rect_center([x, y, width, height]: [f32; 4]) -> [f32; 2] {
    [x + width * 0.5, y + height * 0.5]
}

fn overlap_area(a: [f32; 4], b: [f32; 4]) -> f32 {
    let width = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let height = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    width.max(0.0) * height.max(0.0)
}

fn center_distance(a: [f32; 4], b: [f32; 4]) -> f32 {
    let ac = rect_center(a);
    let bc = rect_center(b);
    (ac[0] - bc[0]).hypot(ac[1] - bc[1])
}

/// The display with the largest overlap with `frame`, else the display whose
/// center is nearest, else the selection's embedded fallback display.
fn display_for_frame(
    environment: &HudEnvironment,
    fallback: HudDisplay,
    frame: [f32; 4],
) -> HudDisplay {
    if environment.displays.is_empty() {
        return fallback;
    }
    if !finite_rect(frame) {
        return display_for_id(environment, fallback);
    }
    let mut overlapping: Option<(f32, HudDisplay)> = None;
    for display in &environment.displays {
        if !finite_rect(display.frame) {
            continue;
        }
        let overlap = overlap_area(display.frame, frame);
        if overlap > 0.0 && overlapping.is_none_or(|(best, _)| overlap > best) {
            overlapping = Some((overlap, *display));
        }
    }
    if let Some((_, display)) = overlapping {
        return display;
    }
    let mut nearest: Option<(f32, HudDisplay)> = None;
    for display in &environment.displays {
        if !finite_rect(display.frame) {
            continue;
        }
        let distance = center_distance(display.frame, frame);
        if nearest.is_none_or(|(best, _)| distance < best) {
            nearest = Some((distance, *display));
        }
    }
    nearest.map_or(fallback, |(_, display)| display)
}

fn display_for_id(environment: &HudEnvironment, fallback: HudDisplay) -> HudDisplay {
    environment
        .displays
        .iter()
        .find(|display| display.id == fallback.id)
        .copied()
        .or_else(|| {
            environment
                .displays
                .iter()
                .min_by(|a, b| {
                    center_distance(a.frame, fallback.frame)
                        .total_cmp(&center_distance(b.frame, fallback.frame))
                })
                .copied()
        })
        .unwrap_or(fallback)
}

/// Clamp an explicit area into `display` while keeping at least
/// `MIN_SELECTION_SIDE` per side (or the display side when smaller). Returns
/// `None` for non-finite or non-positive frames.
pub(crate) fn clamp_area(frame: [f32; 4], display: HudDisplay) -> Option<[f32; 4]> {
    if !finite_rect(frame) || !finite_rect(display.frame) {
        return None;
    }
    let [bx, by, bw, bh] = display.frame;
    let min_width = MIN_SELECTION_SIDE.min(bw);
    let min_height = MIN_SELECTION_SIDE.min(bh);
    let width = frame[2].clamp(min_width, bw);
    let height = frame[3].clamp(min_height, bh);
    let x = frame[0].clamp(bx, bx + bw - width);
    let y = frame[1].clamp(by, by + bh - height);
    Some([x, y, width, height])
}

/// A centered 60% area used only when the previous frame itself is unusable
/// (for example non-finite after an environment change).
pub(crate) fn default_area(display: HudDisplay) -> [f32; 4] {
    let [bx, by, bw, bh] = display.frame;
    let width = (bw * 0.6)
        .max(MIN_SELECTION_SIDE)
        .min(bw.max(MIN_SELECTION_SIDE));
    let height = (bh * 0.6)
        .max(MIN_SELECTION_SIDE)
        .min(bh.max(MIN_SELECTION_SIDE));
    [
        bx + (bw - width).max(0.0) * 0.5,
        by + (bh - height).max(0.0) * 0.5,
        width.max(0.0),
        height.max(0.0),
    ]
}

/// Commit a dragged area on the display it overlaps (or the nearest display),
/// clamped inside that display.
pub(crate) fn area_selection(
    current: &HudSelection,
    frame: [f32; 4],
    environment: &HudEnvironment,
) -> Option<HudSelection> {
    if !finite_rect(frame) || frame[2] < MIN_SELECTION_SIDE || frame[3] < MIN_SELECTION_SIDE {
        return None;
    }
    let display = display_for_frame(environment, current.display, frame);
    let clamped = clamp_area(frame, display)?;
    Some(HudSelection::area(display, clamped))
}

/// Commit a picked window on the display it overlaps (or the nearest one).
pub(crate) fn window_selection(
    current: &HudSelection,
    window: HudWindow,
    environment: &HudEnvironment,
) -> Option<HudSelection> {
    if window.id == 0 || !finite_rect(window.frame) {
        return None;
    }
    let display = display_for_frame(environment, current.display, window.frame);
    Some(HudSelection::window(display, window))
}

/// Apply a committed W/H field edit: finite positive digits clamp to the
/// display bounds and at least `MIN_SELECTION_SIDE`, switching to an Area
/// selection and clearing any window identity.
pub(crate) fn dimension_selection(
    current: &HudSelection,
    width: f32,
    height: f32,
) -> Option<HudSelection> {
    if current.is_empty_area()
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return None;
    }
    let display = current.display;
    let frame = clamp_area([current.frame[0], current.frame[1], width, height], display)?;
    Some(HudSelection::area(display, frame))
}

/// Adapt the selection immediately when the setup target changes. Switching to
/// Full screen selects the whole current display; switching back to Area keeps
/// the rectangle (clearing a window identity) clamped to a valid area;
/// switching to Window waits for the picked [`HudWindow`].
pub(crate) fn apply_target(
    selection: &mut HudSelection,
    target: &mut RecordKind,
    next: RecordKind,
) {
    match next {
        RecordKind::Screen => {
            *selection = HudSelection::full_display(selection.display);
        }
        RecordKind::Area if selection.is_empty_area() => {}
        RecordKind::Area => {
            let display = selection.display;
            let frame =
                clamp_area(selection.frame, display).unwrap_or_else(|| default_area(display));
            *selection = HudSelection::area(display, frame);
        }
        RecordKind::Window => {}
    }
    *target = next;
}

/// Whether a selection is still valid for `target` against the host's current
/// displays and windows. Empty catalogs fall back to the frozen contract's own
/// [`HudSelection::valid_for`] check.
pub(crate) fn selection_is_valid(
    selection: &HudSelection,
    target: RecordKind,
    environment: &HudEnvironment,
) -> bool {
    selection.valid_for(target) && environment_matches(selection, target, environment)
}

/// Whether an already selected ready target is valid without applying the
/// setup editor's minimum area side. Exact picker rectangles, windows, and
/// displays are preserved.
pub(crate) fn direct_selection_is_valid(
    selection: &HudSelection,
    target: RecordKind,
    environment: &HudEnvironment,
) -> bool {
    if target != RecordKind::Area {
        return selection_is_valid(selection, target, environment);
    }
    if selection.window.is_some()
        || !finite_rect(selection.frame)
        || !finite_rect(selection.display.frame)
    {
        return false;
    }
    let [x, y, width, height] = selection.frame;
    let [bx, by, bw, bh] = selection.display.frame;
    if x < bx || y < by || x + width > bx + bw || y + height > by + bh {
        return false;
    }
    environment_matches(selection, target, environment)
}

fn environment_matches(
    selection: &HudSelection,
    target: RecordKind,
    environment: &HudEnvironment,
) -> bool {
    if !environment.displays.is_empty() {
        let Some(current) = environment
            .displays
            .iter()
            .find(|display| display.id == selection.display.id)
        else {
            return false;
        };
        if *current != selection.display {
            return false;
        }
    }
    if target == RecordKind::Window {
        let Some(window) = &selection.window else {
            return false;
        };
        if !environment.windows.is_empty() {
            let Some(current) = environment
                .windows
                .iter()
                .find(|candidate| candidate.id == window.id)
            else {
                return false;
            };
            if current.frame != window.frame {
                return false;
            }
        }
    }
    true
}

fn nearest_window(windows: &[HudWindow], frame: [f32; 4]) -> Option<HudWindow> {
    let mut nearest: Option<(f32, HudWindow)> = None;
    for window in windows {
        if window.id == 0 || !finite_rect(window.frame) {
            continue;
        }
        let distance = center_distance(window.frame, frame);
        if nearest.as_ref().is_none_or(|(best, _)| distance < *best) {
            nearest = Some((distance, window.clone()));
        }
    }
    nearest.map(|(_, window)| window)
}

fn fallback_display(environment: &HudEnvironment, selection: &HudSelection) -> HudDisplay {
    if environment.displays.is_empty() {
        return selection.display;
    }
    environment
        .displays
        .iter()
        .find(|display| display.id == selection.display.id)
        .copied()
        .unwrap_or_else(|| display_for_frame(environment, selection.display, selection.frame))
}

/// Replace an invalid selection with the nearest valid one:
/// - Full screen selects its display's current full frame.
/// - Area clamps its rectangle into the current/nearest display.
/// - Window follows a moved window with the same id, else the nearest
///   available window, else falls back to a clamped Area (changing `target`).
///
/// Returns true when the selection or target changed.
pub(crate) fn reconcile_selection(
    selection: &mut HudSelection,
    target: &mut RecordKind,
    environment: &HudEnvironment,
) -> bool {
    if selection_is_valid(selection, *target, environment) {
        return false;
    }
    let original_selection = selection.clone();
    let original_target = *target;
    let display = fallback_display(environment, selection);
    match *target {
        RecordKind::Area if selection.is_empty_area() => {
            *selection = HudSelection::empty_area(display);
        }
        RecordKind::Screen => {
            *selection = HudSelection::full_display(display);
        }
        RecordKind::Area => {
            let frame =
                clamp_area(selection.frame, display).unwrap_or_else(|| default_area(display));
            *selection = HudSelection::area(display, frame);
        }
        RecordKind::Window => {
            if let Some(window) = selection.window.clone()
                && !environment.windows.is_empty()
            {
                if let Some(current) = environment
                    .windows
                    .iter()
                    .find(|candidate| candidate.id == window.id && finite_rect(candidate.frame))
                    .cloned()
                {
                    let chosen = display_for_frame(environment, display, current.frame);
                    *selection = HudSelection::window(chosen, current);
                } else if let Some(nearest) = nearest_window(&environment.windows, selection.frame)
                {
                    let chosen = display_for_frame(environment, display, nearest.frame);
                    *selection = HudSelection::window(chosen, nearest);
                } else {
                    let frame = clamp_area(selection.frame, display)
                        .unwrap_or_else(|| default_area(display));
                    *selection = HudSelection::area(display, frame);
                    *target = RecordKind::Area;
                }
            } else if let Some(window) = selection.window.clone() {
                *selection = HudSelection::window(display, window);
            } else if let Some(nearest) = nearest_window(&environment.windows, selection.frame) {
                let chosen = display_for_frame(environment, display, nearest.frame);
                *selection = HudSelection::window(chosen, nearest);
            } else {
                let frame =
                    clamp_area(selection.frame, display).unwrap_or_else(|| default_area(display));
                *selection = HudSelection::area(display, frame);
                *target = RecordKind::Area;
            }
        }
    }
    *selection != original_selection || *target != original_target
}
