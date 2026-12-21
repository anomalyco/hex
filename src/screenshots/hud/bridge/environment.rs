//! Host environment snapshot for the HUD controller: current displays and
//! pointer, selectable capture windows, and real audio input availability.
//! Camera discovery is an explicit off-thread authorized-only listing owned by
//! the bridge, never part of this synchronous environment load.

use crate::app_settings::RecordKind;
use crate::capture_host::CaptureTarget;
use crate::rune_ui::capture_capsule::hud::contract::{HudDisplay, HudSelection, HudWindow};
use scrawl_capture::model::TargetInfo;
use scrawl_capture::screens::Screen;

use super::super::selection;
use super::super::settings::normalize_names;
use super::super::state::{HudAvailability, HudEnvironment};

pub(super) struct LoadedEnvironment {
    pub(super) screens: Vec<Screen>,
    pub(super) displays: Vec<HudDisplay>,
    pub(super) windows: Vec<HudWindow>,
    pub(super) pointer: Option<[f64; 2]>,
    pub(super) availability: HudAvailability,
}

/// Read displays, pointer, selectable windows, and real microphone names.
/// Called only after Screen Recording permission is usable; never queries
/// cameras synchronously.
pub(super) fn load() -> LoadedEnvironment {
    let screens = scrawl_capture::screens::current();
    let displays = screens.iter().map(HudDisplay::from).collect();
    let scale = crate::capture_host::pixels_per_point();
    let targets = scrawl_capture::capture::list_selectable_windows();
    let windows = convert_windows(&targets, scale);
    let availability = audio_availability(crate::screenshots::toolbar::microphones());
    LoadedEnvironment {
        screens,
        displays,
        windows,
        pointer: scrawl_capture::screens::pointer(),
        availability,
    }
}

/// Convert real microphone names into controller availability. System audio
/// is offered on macOS; camera devices are supplied by [`super::camera`].
pub(super) fn audio_availability(microphones: Vec<String>) -> HudAvailability {
    HudAvailability {
        microphones: normalize_names(microphones),
        system_audio_available: true,
    }
}

/// Convert selectable capture windows at `scale` engine units per point into
/// global top-left point windows. Windows without an id or invalid frame are
/// ignored.
pub(super) fn convert_windows(targets: &[TargetInfo], scale: f64) -> Vec<HudWindow> {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    targets
        .iter()
        .filter_map(|target| {
            let id = target.window_id.filter(|id| *id != 0)?;
            let frame = target.frame;
            let frame = [
                (frame.x / scale) as f32,
                (frame.y / scale) as f32,
                (frame.width / scale) as f32,
                (frame.height / scale) as f32,
            ];
            if !frame.iter().all(|value| value.is_finite()) || frame[2] <= 0.0 || frame[3] <= 0.0 {
                return None;
            }
            let label = crate::rune_ui::capture_capsule::picker::window_label(
                target.app.as_deref(),
                target.window_title.as_deref(),
                frame,
            );
            Some(HudWindow { id, label, frame })
        })
        .collect()
}

fn contains([x, y, width, height]: [f32; 4], point: [f32; 2]) -> bool {
    point[0] >= x && point[0] < x + width && point[1] >= y && point[1] < y + height
}

fn display_for_rect(
    screens: &[Screen],
    displays: &[HudDisplay],
    rect: [f32; 4],
    fallback: HudDisplay,
) -> HudDisplay {
    let rect64 = rect.map(f64::from);
    scrawl_capture::screens::index_for_rect(screens, rect64)
        .and_then(|index| displays.get(index).copied())
        .unwrap_or(fallback)
}

/// Initial setup selection on the pointer's display (or primary). Full screen
/// selects the whole display; Area starts with a centered valid area; Window
/// picks the window under the pointer when there is one, else opens with a
/// valid area frame and Window target until the person picks a window.
pub(super) fn initial_selection(
    screens: &[Screen],
    displays: &[HudDisplay],
    windows: &[HudWindow],
    pointer: Option<[f64; 2]>,
    target: RecordKind,
) -> Option<HudSelection> {
    if screens.is_empty() || displays.is_empty() {
        return None;
    }
    let index = pointer
        .and_then(|at| scrawl_capture::screens::index_at(screens, at))
        .unwrap_or(0)
        .min(displays.len() - 1);
    let display = displays[index];
    match target {
        RecordKind::Screen => Some(HudSelection::full_display(display)),
        RecordKind::Area => Some(HudSelection::area(
            display,
            selection::default_area(display),
        )),
        RecordKind::Window => {
            if let Some(point) = pointer {
                let point = [point[0] as f32, point[1] as f32];
                if let Some(window) = windows
                    .iter()
                    .find(|window| contains(window.frame, point))
                    .cloned()
                {
                    let chosen = display_for_rect(screens, displays, window.frame, display);
                    return Some(HudSelection::window(chosen, window));
                }
            }
            Some(HudSelection::area(
                display,
                selection::default_area(display),
            ))
        }
    }
}

pub(super) fn controller_environment(loaded: &LoadedEnvironment) -> HudEnvironment {
    HudEnvironment {
        displays: loaded.displays.clone(),
        windows: loaded.windows.clone(),
    }
}

/// Resolve a ready selected capture target to its exact HUD target and
/// selection. Areas keep their exact global rectangle, windows keep their id
/// and current frame, displays select the display holding the requested
/// global point. Pointer targets resolve to the current pointer display.
pub(super) fn ready_selection(
    loaded: &LoadedEnvironment,
    target: CaptureTarget,
) -> Option<(RecordKind, HudSelection)> {
    if loaded.screens.is_empty() || loaded.displays.is_empty() {
        return None;
    }
    match target {
        CaptureTarget::Area { rect } => {
            if !rect.iter().all(|value| value.is_finite()) || rect[2] <= 0.0 || rect[3] <= 0.0 {
                return None;
            }
            let frame = rect.map(|value| value as f32);
            let index = scrawl_capture::screens::index_for_rect(&loaded.screens, rect)?;
            let display = *loaded.displays.get(index)?;
            Some((RecordKind::Area, HudSelection::area(display, frame)))
        }
        CaptureTarget::Window { id } => {
            if id == 0 {
                return None;
            }
            let window = loaded
                .windows
                .iter()
                .find(|window| window.id == id)?
                .clone();
            let fallback = *loaded.displays.first()?;
            let display =
                display_for_rect(&loaded.screens, &loaded.displays, window.frame, fallback);
            Some((RecordKind::Window, HudSelection::window(display, window)))
        }
        CaptureTarget::Display { at } => {
            if !at.iter().all(|value| value.is_finite()) {
                return None;
            }
            let index = scrawl_capture::screens::index_at(&loaded.screens, at)?;
            let display = *loaded.displays.get(index)?;
            Some((RecordKind::Screen, HudSelection::full_display(display)))
        }
        CaptureTarget::Pointer => {
            let index = loaded
                .pointer
                .and_then(|at| scrawl_capture::screens::index_at(&loaded.screens, at))
                .unwrap_or(0);
            let display = *loaded.displays.get(index)?;
            Some((RecordKind::Screen, HudSelection::full_display(display)))
        }
        CaptureTarget::Phone => None,
    }
}

/// Convert a pointer target into a stable global display target at the
/// request time so permission resume selects the same display even if the
/// pointer moves.
pub(super) fn canonical_target(target: CaptureTarget) -> CaptureTarget {
    match target {
        CaptureTarget::Pointer => {
            let screens = scrawl_capture::screens::current();
            let pointer = scrawl_capture::screens::pointer();
            canonical_pointer_target(&screens, pointer)
        }
        other => other,
    }
}

pub(super) fn canonical_pointer_target(
    screens: &[Screen],
    pointer: Option<[f64; 2]>,
) -> CaptureTarget {
    let point = pointer
        .filter(|point| point.iter().all(|value| value.is_finite()))
        .or_else(|| {
            screens
                .first()
                .map(|screen| [screen.frame[0], screen.frame[1]])
        })
        .unwrap_or([0.0, 0.0]);
    CaptureTarget::Display { at: point }
}

/// Basic validation before accepting a direct start request. Detailed
/// display/window matching happens against the loaded environment.
pub(super) fn target_is_ready(target: CaptureTarget) -> bool {
    match target {
        CaptureTarget::Pointer => true,
        CaptureTarget::Area { rect } => {
            rect.iter().all(|value| value.is_finite()) && rect[2] > 0.0 && rect[3] > 0.0
        }
        CaptureTarget::Window { id } => id != 0,
        CaptureTarget::Display { at } => at.iter().all(|value| value.is_finite()),
        CaptureTarget::Phone => false,
    }
}
