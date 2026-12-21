//! Hex's own windows: which a capture leaves out of its recording, and
//! which it looks through for clicks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use scrawl_capture::capture::OwnWindows;

#[cfg(all(target_os = "macos", hex_capture))]
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the HUD overlay host and input filter consume the private-window API"
    )
)]
mod hud_windows;
#[cfg(all(target_os = "macos", hex_capture))]
pub use hud_windows::{HudWindowRegistration, hud_window_ids, is_hud_window, register_hud_window};
#[cfg(test)]
mod tests;

/// Hex's windows a capture leaves out of its recording, one per role. A
/// capture reads them when it starts.
pub(super) static OWN_WINDOWS: Mutex<OwnWindowIds> = Mutex::new(OwnWindowIds {
    capsule: None,
    ink: None,
    picker: None,
    history: None,
    dims: [None; DIM_WINDOWS],
});

/// How many displays a Screenshots recording dims: one overlay each.
pub const DIM_WINDOWS: usize = 6;

/// The window holding each [`OwnWindow`] role.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct OwnWindowIds {
    pub(super) capsule: Option<u32>,
    pub(super) ink: Option<u32>,
    pub(super) picker: Option<u32>,
    pub(super) history: Option<u32>,
    pub(super) dims: [Option<u32>; DIM_WINDOWS],
}

impl OwnWindowIds {
    /// Every window held, which a recording leaves out.
    pub(super) fn excluded(self) -> Vec<u32> {
        let Self {
            capsule,
            ink,
            picker,
            history,
            dims,
        } = self;
        [capsule, ink, picker, history]
            .into_iter()
            .chain(dims)
            .flatten()
            .collect()
    }
}

/// Which of Hex's windows a capture leaves out.
#[derive(Clone, Copy, Debug)]
pub enum OwnWindow {
    /// A panel far larger than the pill: click-through but for the pill
    /// ([`super::set_capsule_pill`]).
    Capsule,
    /// Click-through, so a click on it never counts as a click on Hex.
    Ink,
    /// The on-screen picker, hidden before the capture it starts records.
    Picker,
    /// A Screenshots recording's dim over display `n`: click-through, so a
    /// click on it is a click on what it dims.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Dim(usize),
}

/// Leaves `window` out of every later capture's recording, replacing the
/// window that last held `role`. Rune makes the overlays' windows for each
/// show (#1315), so one made while a capture records joins it too.
pub fn exclude_window(role: OwnWindow, window: u32) {
    let mut own = OWN_WINDOWS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    *match role {
        OwnWindow::Capsule => &mut own.capsule,
        OwnWindow::Ink => &mut own.ink,
        OwnWindow::Picker => &mut own.picker,
        OwnWindow::Dim(n) => match own.dims.get_mut(n) {
            Some(dim) => dim,
            None => return,
        },
    } = Some(window);
    let joined = own_windows_of(&own);
    drop(own);
    let Some(source) = super::ink_source() else {
        return;
    };
    for (ids, list) in [
        (&*source.telemetry.excluded_window_ids, joined.excluded),
        (&source.telemetry.passthrough_window_ids, joined.passthrough),
    ] {
        let mut ids = ids.lock().unwrap_or_else(|error| error.into_inner());
        for id in list {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
}

/// Private screenshot and HUD windows stay out of recordings even when
/// overlays are shown.
static ALWAYS_EXCLUDED: LazyLock<Arc<Mutex<Vec<u32>>>> =
    LazyLock::new(|| Arc::new(Mutex::new(Vec::new())));

/// Rebuild from current IDs so a closed window cannot leave a stale exclusion.
#[cfg(any(test, target_os = "macos"))]
pub(super) fn set_excluded(target: &Mutex<Vec<u32>>, pins: Vec<u32>) {
    *target.lock().unwrap_or_else(|error| error.into_inner()) = pins;
}

/// Replay observes the role snapshot; active recordings observe the shared list.
#[cfg(all(target_os = "macos", hex_capture))]
pub fn set_history_window(id: Option<u32>) {
    let mut own = OWN_WINDOWS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    own.history = id.filter(|&id| id != 0);
    sync_private_windows(own.history);
}

#[cfg(all(target_os = "macos", hex_capture))]
pub fn history_window() -> Option<u32> {
    OWN_WINDOWS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .history
}

#[cfg(all(target_os = "macos", hex_capture))]
pub fn sync_screenshot_pin_windows() {
    let own = OWN_WINDOWS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    sync_private_windows(own.history);
}

#[cfg(all(target_os = "macos", hex_capture))]
fn sync_private_windows(history: Option<u32>) {
    let hud = hud_window_ids();

    scrawl_capture::capture::set_private_excluded_windows(hud.clone());
    scrawl_capture::capture::set_history_excluded_window(history);
    let pins = crate::rune_ui::screenshot_pin::excluded_windows();

    let ids = private_window_ids(pins, history, hud);
    set_excluded(&ALWAYS_EXCLUDED, ids);
}

/// Pins, visible Capture History and private HUD windows, deduplicated, never
/// leaving a zero ID behind.
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
fn private_window_ids(pins: Vec<u32>, history: Option<u32>, hud: Vec<u32>) -> Vec<u32> {
    let mut ids = Vec::new();

    for id in pins.into_iter().chain(history).chain(hud) {
        if id != 0 && !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// A HUD window opened, closed or changed IDs: refresh active recordings and
/// surviving input filtering, and keep history/pins in the shared exclusions.
#[cfg(all(target_os = "macos", hex_capture))]
fn on_hud_windows_changed(old: &[u32], new: &[u32]) {
    let history = OWN_WINDOWS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .history;

    sync_private_windows(history);
    sync_active_hud_exclusions(old, new);
}

#[cfg(all(target_os = "macos", hex_capture))]
fn sync_active_hud_exclusions(old: &[u32], new: &[u32]) {
    let Some(source) = super::ink_source() else {
        return;
    };
    let own = OWN_WINDOWS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let roles = own.excluded();
    let history = own.history;

    drop(own);
    let pins = crate::rune_ui::screenshot_pin::excluded_windows();

    let mut ids = source
        .telemetry
        .excluded_window_ids
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    ids.retain(|id| {
        !old.contains(id)
            || new.contains(id)
            || roles.contains(id)
            || history == Some(*id)
            || pins.contains(id)
    });
    for &id in new {
        if id != 0 && !ids.contains(&id) {
            ids.push(id);
        }
    }
}

/// What a capture leaves out of its recording (every window Hex named) and
/// looks through for clicks: the ink overlay, and the capsule's panel, which
/// lets clicks through everywhere but its pill. Clicks on the pill never
/// reach the engine ([`super::CapsulePill`]).
pub(super) fn own_windows_of(own: &OwnWindowIds) -> OwnWindows {
    #[cfg_attr(
        not(all(target_os = "macos", hex_capture)),
        allow(unused_mut, reason = "HUD window exclusions are macOS-only")
    )]
    let mut excluded = own.excluded();

    #[cfg(all(target_os = "macos", hex_capture))]
    {
        for id in hud_window_ids() {
            if !excluded.contains(&id) {
                excluded.push(id);
            }
        }
    }
    OwnWindows {
        excluded,
        always_excluded: Arc::clone(&ALWAYS_EXCLUDED),
        passthrough: [own.ink, own.capsule]
            .into_iter()
            .chain(own.dims)
            .flatten()
            .collect(),
        recorded: Arc::clone(&OWN_WINDOWS_RECORDED),
    }
}

/// `capture.show_overlays_in_recordings`: while set, a capture records every
/// window of Hex's, its overlays included. A recording capture follows a
/// change at once.
static OWN_WINDOWS_RECORDED: LazyLock<Arc<AtomicBool>> = LazyLock::new(Arc::default);

/// Explicitly allows (or clears) one Hex overlay window in recordings even
/// when `capture.show_overlays_in_recordings` is off.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn allow_own_window_in_capture(window: Option<u32>) {
    scrawl_capture::set_allowed_own_window(window);
}

/// Lets captures record Hex's own windows, or leaves them out again.
pub fn record_own_windows(recorded: bool) {
    OWN_WINDOWS_RECORDED.store(recorded, Ordering::Release);
}

/// Whether screen recordings may show Hex's overlays, as last saved.
pub fn own_windows_recorded() -> bool {
    OWN_WINDOWS_RECORDED.load(Ordering::Acquire)
}

// ---------------------------------------------------------------------------
// Capsule pill geometry & per-display DPI scaling.

/// The capsule's pill `[x, y, w, h]` in its panel's points while it shows.
static CAPSULE_PILL: Mutex<Option<[f32; 4]>> = Mutex::new(None);

/// Where the capsule's pill is in its panel while it shows, `None` when it
/// hides: the capsule's panel is far larger than the pill and lets clicks
/// through everywhere else.
pub fn set_capsule_pill(pill: Option<[f32; 4]>) {
    *CAPSULE_PILL
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = pill;
}

/// The capsule's pill in its panel's points, while it shows.
#[cfg(target_os = "linux")]
pub fn capsule_pill() -> Option<[f32; 4]> {
    *CAPSULE_PILL
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

/// Points from the screen's top to the capsule's panel, as last placed: its
/// margin under the menu bar plus any drop below a meeting capsule.
#[cfg(target_os = "linux")]
static CAPSULE_MARGIN: Mutex<Option<f32>> = Mutex::new(None);

/// Where the capsule's panel was placed, in points from the screen's top.
#[cfg(target_os = "linux")]
pub fn set_capsule_margin(margin: f32) {
    *CAPSULE_MARGIN
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(margin);
}

/// The capsule panel's placed margin from the screen's top, once placed.
#[cfg(target_os = "linux")]
pub fn capsule_margin() -> Option<f32> {
    *CAPSULE_MARGIN
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

/// The engine's units per overlay point on the primary display: Windows'
/// targets, windows, and pointer are physical pixels; elsewhere both are points.
pub fn pixels_per_point() -> f64 {
    #[cfg(target_os = "windows")]
    return scrawl_capture::win::primary_monitor().map_or(1.0, |monitor| monitor.scale);
    #[cfg(not(target_os = "windows"))]
    1.0
}

/// The display an overlay over a global engine point goes on, and how that
/// display's points map to the engine's units. Rune reads an overlay's rect
/// in points from its display's top-left, at that display's own scale; on
/// Windows each monitor has its own, so an overlay over a secondary display
/// of another scale must target that display rather than the primary one.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplaySpace {
    pub target: rune::DisplayTarget,
    /// The display's top-left, in the engine's units.
    pub origin: [f64; 2],
    /// The engine's units per point on the display.
    pub scale: f64,
}

impl Default for DisplaySpace {
    fn default() -> Self {
        Self {
            target: rune::DisplayTarget::Primary,
            origin: [0.0, 0.0],
            scale: 1.0,
        }
    }
}

impl DisplaySpace {
    /// `rect`, a global frame in the engine's units, in the display's points
    /// from its top-left: the rect an overlay on [`Self::target`] covers it at.
    pub fn local_points(&self, rect: [f64; 4]) -> [f32; 4] {
        let [x, y, w, h] = rect;
        [
            (x - self.origin[0]) / self.scale,
            (y - self.origin[1]) / self.scale,
            w / self.scale,
            h / self.scale,
        ]
        .map(|v| v as f32)
    }
}

/// The [`DisplaySpace`] of the display holding the global engine point
/// `(x, y)`, else the nearest one. Off Windows overlays keep the primary
/// display, whose top-left is the global origin.
pub fn display_space_at(x: f64, y: f64) -> DisplaySpace {
    #[cfg(target_os = "windows")]
    if let Some(monitor) = scrawl_capture::win::monitor_at(x, y)
        && monitor.scale.is_finite()
        && monitor.scale > 0.0
    {
        return DisplaySpace {
            target: rune::DisplayTarget::Native(rune::NativeDisplayId::Windows(monitor.handle)),
            origin: [monitor.rect[0], monitor.rect[1]],
            scale: monitor.scale,
        };
    }
    let _ = (x, y);
    DisplaySpace {
        scale: pixels_per_point(),
        ..DisplaySpace::default()
    }
}

/// Whether a click lands on the capsule's pill, which takes it, rather than
/// the app beneath. Queries window placement outside [`super::LiveInput`]'s
/// mutex at most every 250 ms and uses the panel's own monitor DPI scale.
#[derive(Clone, Copy)]
struct CachedPanel {
    at: std::time::Instant,
    window: u32,
    placement: Option<([f64; 2], f64)>,
}

#[derive(Default)]
pub(super) struct CapsulePill {
    panel: Option<CachedPanel>,
}

impl CapsulePill {
    pub(super) fn contains(&mut self, x: f64, y: f64) -> bool {
        let Some(pill) = *CAPSULE_PILL
            .lock()
            .unwrap_or_else(|error| error.into_inner())
        else {
            return false;
        };
        let Some(window) = OWN_WINDOWS
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .capsule
        else {
            return false;
        };
        let placement = match self.panel {
            Some(cached)
                if cached.window == window
                    && cached.at.elapsed() < std::time::Duration::from_millis(250) =>
            {
                cached.placement
            }
            _ => {
                let placement =
                    panel_origin_and_scale(&scrawl_capture::windows::raw_windows(), window);
                self.panel = Some(CachedPanel {
                    at: std::time::Instant::now(),
                    window,
                    placement,
                });
                placement
            }
        };
        placement.is_some_and(|(origin, scale)| on_pill(origin, pill, scale, x, y))
    }
}

#[cfg(test)]
pub(super) fn panel_origin(
    windows: &[scrawl_capture::windows::RawWindow],
    window: u32,
) -> Option<[f64; 2]> {
    panel_origin_and_scale(windows, window).map(|(origin, _)| origin)
}

fn panel_origin_and_scale(
    windows: &[scrawl_capture::windows::RawWindow],
    window: u32,
) -> Option<([f64; 2], f64)> {
    let w = windows.iter().find(|w| w.id == window)?;
    let origin = [w.bounds[0], w.bounds[1]];
    let center = [
        w.bounds[0] + w.bounds[2] * 0.5,
        w.bounds[1] + w.bounds[3] * 0.5,
    ];
    Some((origin, scale_at_point(center[0], center[1])))
}

fn scale_at_point(x: f64, y: f64) -> f64 {
    #[cfg(target_os = "windows")]
    {
        scrawl_capture::screens::displays()
            .into_iter()
            .find(|d| {
                x >= d.frame[0]
                    && x < d.frame[0] + d.frame[2]
                    && y >= d.frame[1]
                    && y < d.frame[1] + d.frame[3]
            })
            .map(|d| d.scale)
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or_else(pixels_per_point)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (x, y);
        1.0
    }
}

pub(super) fn on_pill(origin: [f64; 2], pill: [f32; 4], scale: f64, x: f64, y: f64) -> bool {
    let [px, py, pw, ph] = pill.map(|v| f64::from(v) * scale);
    let (left, top) = (origin[0] + px, origin[1] + py);
    x >= left && x <= left + pw && y >= top && y <= top + ph
}
