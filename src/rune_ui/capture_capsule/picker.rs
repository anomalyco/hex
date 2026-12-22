//! The on-screen picker: while the capsule picks a Window, an Area, or the
//! Screen, a full-screen Rune overlay on the pointer's display dims all but
//! what a click would record, tints and outlines it, and labels it, as
//! Scrawl's picker window and its Metal dim do. A click on a window records
//! it (on no window, the display), a drag records the area, and on Screen a
//! click records the display.
//!
//! It takes the pointer only while it shows and never takes focus: Escape
//! and the capture shortcut reach the capsule through Hex's tap, and the
//! shortcut records what the picker shows ([`PickerOverlay::aim`]).
//!
//! [`Scene::at`] decides what shows from the mode, the windows, the pointer
//! and the drag; the view only draws it, and Rune's springs move the target
//! between windows. The dim is one element, a border reaching past every
//! edge of the display around the target, so it moves with the target in
//! one piece.

mod badge_layout;
pub(crate) mod bar_place;
mod canvas;
#[cfg(all(test, target_os = "macos"))]
mod controls_tests;
mod frozen;
#[cfg(all(test, target_os = "macos"))]
mod frozen_tests;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use frozen_tests::exercise_picker;
#[cfg(all(test, target_os = "macos"))]
mod perf_tests;
mod presentation;
mod reticle;
pub(crate) mod unified;
mod unified_bar;
#[cfg(target_os = "macos")]
mod unified_options;
#[cfg(all(test, target_os = "macos"))]
mod unified_options_tests;
#[cfg(all(test, target_os = "macos"))]
mod unified_tests;
#[cfg(all(test, target_os = "macos"))]
mod unified_timer_tests;
mod windows;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::{Live, OverlayHandle, OverlayInput, Phase, Spring, TextStyle, Tx};

#[cfg(all(test, target_os = "macos"))]
pub(super) use self::canvas::desk;
#[cfg(target_os = "macos")]
pub(super) use self::canvas::dim;
pub(crate) use self::canvas::view;
pub(super) use self::canvas::{DimStyle, badge_pill};
pub(crate) use self::frozen::FrozenDisplay;
use super::flow::{Action, Mode};
use crate::capture_host::CaptureTarget;
use windows::{hit, picker_windows, still_purpose};

/// The dim outside the target, as Scrawl's.
const DIM: f32 = 0.32;
/// A window's tint, and its outline.
const TINT: f32 = 0.13;
const WINDOW_RADIUS: f32 = 10.0;
const WINDOW_RING: f32 = 2.0;
const AREA_RING: f32 = 1.0;
/// The dark hairline just outside the area's white ring, so the area reads
/// over white content as well as dark (Scrawl's vanishes over white).
const AREA_EDGE: f32 = 0.5;
/// The target moving to the next window, growing, or closing.
const MOVE: Spring = Spring::new(0.24, 0.0);
pub(super) const FADE: Spring = Spring::new(0.20, 0.0);
const BADGE_H: f32 = 22.0;
const BADGE_PX: f32 = 8.0;
/// Clear of the crosshair's arms.
const POINTER_GAP: f32 = 14.0;
const BADGE_MARGIN: f32 = 8.0;
const BADGE_MAX: f32 = 480.0;
const BADGE_TEXT: TextStyle = TextStyle::new(12.0, 530.0).features("'tnum' 1");
/// The smallest area a recording keeps, points a side. Shot and Copy Text
/// accept any positive area.
pub(crate) const MIN_RECORD_AREA_SIDE: f32 = 36.0;
/// The camera that stands in for the pointer over windows.
const CAMERA: f32 = 40.0;
pub(crate) const FULL_SCREEN: &str = "Full screen · Click to record";
/// How long the picker's exit gets before its overlay hides.
const HIDE_AFTER_S: f64 = 0.35;
/// A pick that started no capture this long after shows the picker again.
const RETRY_AFTER_S: f64 = 2.0;
/// How often the open picker looks for the pointer on another display. The
/// capsule, pinned to a measured screen, re-reads it on the same cadence so
/// the two cross displays together.
pub(super) const DISPLAY_EVERY: Duration = Duration::from_millis(100);

// ─── Geometry ────────────────────────────────────────────────────────────────

/// A window the picker can record, in global top-left points.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Window {
    pub(crate) id: u32,
    pub(crate) frame: [f32; 4],
    pub(crate) label: String,
    /// Hex's visible Capture History panel: a still window target only.
    pub(crate) own: bool,
}

impl Window {
    /// `target`'s window, at `scale` engine units per point.
    pub(super) fn from_target(
        target: &scrawl_capture::model::TargetInfo,
        scale: f64,
    ) -> Option<Self> {
        let f = target.frame;
        let frame = [f.x, f.y, f.width, f.height].map(|v| (v / scale) as f32);
        Some(Self {
            id: target.window_id?,
            label: window_label(target.app.as_deref(), target.window_title.as_deref(), frame),
            frame,
            own: false,
        })
    }
}

/// "App — Title", the app alone when the title adds nothing, else the
/// window's size.
pub(crate) fn window_label(app: Option<&str>, title: Option<&str>, frame: [f32; 4]) -> String {
    match (app, title) {
        (Some(app), Some(title)) if !title.is_empty() && title != app => {
            format!("{app} — {title}")
        }
        (Some(app), _) => app.to_owned(),
        _ => size_label(frame[2], frame[3]),
    }
}

fn size_label(w: f32, h: f32) -> String {
    format!("{} × {}", w.round() as i32, h.round() as i32)
}

/// The front-most non-own window holding `p`; `windows` run front to back.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn window_at(windows: &[Window], point: [f32; 2]) -> Option<&Window> {
    hit(windows, point, false)
}

fn clamp_point([x, y]: [f32; 2], [w, h]: [f32; 2]) -> [f32; 2] {
    [x.clamp(0.0, w), y.clamp(0.0, h)]
}

/// The same display-local rectangle drives the preview, shortcut and release.
pub(crate) fn area_rect(
    a: [f32; 2],
    b: [f32; 2],
    size: [f32; 2],
    purpose: unified::Purpose,
) -> Option<[f32; 4]> {
    let [a, b] = [a, b].map(|p| clamp_point(p, size));
    if a[0] == b[0] || a[1] == b[1] {
        return None;
    }
    let axis = |start: f32, end: f32, limit: f32| {
        let length = (end - start).abs();
        if purpose != unified::Purpose::Record || length >= MIN_RECORD_AREA_SIDE {
            return (start.min(end), length);
        }
        // Grow from the press in the drag direction, shifting only at an edge.
        let length = MIN_RECORD_AREA_SIDE.min(limit);
        let origin = if end < start { start - length } else { start };
        (origin.clamp(0.0, limit - length), length)
    };
    let (x, w) = axis(a[0], b[0], size[0]);
    let (y, h) = axis(a[1], b[1], size[1]);
    Some([x, y, w, h])
}

fn clip_rect([x, y, w, h]: [f32; 4], [sw, sh]: [f32; 2]) -> [f32; 4] {
    let x0 = x.clamp(0.0, sw);
    let y0 = y.clamp(0.0, sh);
    [
        x0,
        y0,
        (x + w).clamp(0.0, sw) - x0,
        (y + h).clamp(0.0, sh) - y0,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Anchor {
    /// Beside the pointer at one of the area's corners, on the outside of
    /// the area (away from where the drag began), as CleanShot's readout
    /// sits by its crosshair; it flips to the other side at the display's
    /// edges.
    Pointer([f32; 2]),
    /// Centred on the target.
    Center,
}

/// Where a badge of `size` sits by `rect`, kept on the display.
fn place_badge(
    [x, y, w, h]: [f32; 4],
    [bw, bh]: [f32; 2],
    [sw, sh]: [f32; 2],
    anchor: Anchor,
    gap: f32,
) -> [f32; 2] {
    let (bx, by) = match anchor {
        Anchor::Pointer([px, py]) => {
            let [px, py] = [px.clamp(x, x + w), py.clamp(y, y + h)];
            let after_x = px + gap;
            let before_x = px - gap - bw;
            let after_y = py + gap;
            let before_y = py - gap - bh;
            let fits_x = |bx: f32| bx >= BADGE_MARGIN && bx + bw <= sw - BADGE_MARGIN;
            let fits_y = |by: f32| by >= BADGE_MARGIN && by + bh <= sh - BADGE_MARGIN;
            let (first_x, second_x) = if px >= x + w * 0.5 {
                (after_x, before_x)
            } else {
                (before_x, after_x)
            };
            let (first_y, second_y) = if py >= y + h * 0.5 {
                (after_y, before_y)
            } else {
                (before_y, after_y)
            };
            (
                if fits_x(first_x) { first_x } else { second_x },
                if fits_y(first_y) { first_y } else { second_y },
            )
        }
        Anchor::Center => (x + (w - bw) / 2.0, y + (h - bh) / 2.0),
    };
    let max_x = (sw - BADGE_MARGIN - bw).max(BADGE_MARGIN);
    let max_y = (sh - BADGE_MARGIN - bh).max(BADGE_MARGIN);
    [bx.clamp(BADGE_MARGIN, max_x), by.clamp(BADGE_MARGIN, max_y)]
}

// ─── Scene ───────────────────────────────────────────────────────────────────

/// What the target is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Nothing yet: the dim covers the display, closed onto a point.
    None,
    Window,
    Area,
    Screen,
}

/// The badge: its rect and text, and the key its text crossfades on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Badge {
    pub(crate) rect: [f32; 4],
    pub(crate) text: String,
    key: String,
}

impl Badge {
    /// Nothing to say yet: mounted unseen at `at`, so the first badge fades
    /// in rather than appearing.
    fn empty([x, y]: [f32; 2]) -> Self {
        Self {
            rect: [x, y, 2.0 * BADGE_PX, BADGE_H],
            text: String::new(),
            key: String::new(),
        }
    }
}

/// What the picker draws, in the display's points.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Scene {
    /// False while it fades out (and before it fades in).
    pub(crate) on: bool,
    pub(crate) size: [f32; 2],
    pub(crate) kind: Kind,
    pub(crate) target: [f32; 4],
    pub(crate) badge: Option<Badge>,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            on: false,
            size: [1440.0, 900.0],
            kind: Kind::None,
            target: [720.0, 450.0, 0.0, 0.0],
            badge: None,
        }
    }
}

/// Where the picker is: what it picks, on which display, over what.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Aim {
    pub(crate) mode: Mode,
    /// The display, in global points.
    pub(crate) display: [f32; 4],
    /// The display's id, so a frame frozen at open matches only its own
    /// display.
    pub(crate) display_id: Option<u32>,
    /// Front to back, in global points; `None` while they load.
    pub(crate) windows: Option<Vec<Window>>,
    /// The pointer and a drag's start, in the display's points.
    pub(crate) pointer: Option<[f32; 2]>,
    pub(crate) drag: Option<[f32; 2]>,
    /// The engine's units per point on the display: global points are the
    /// engine's units over this display's scale.
    pub(crate) scale: f64,
}

impl Aim {
    fn size(&self) -> [f32; 2] {
        [self.display[2], self.display[3]]
    }

    fn global(&self, [x, y]: [f32; 2]) -> [f64; 2] {
        [
            f64::from(self.display[0] + x),
            f64::from(self.display[1] + y),
        ]
    }

    /// The window under the pointer, in global points. Hex's own Capture
    /// History panel is hittable only for still window shots.
    fn hovered(&self, purpose: unified::Purpose) -> Option<&Window> {
        self.hovered_allowing(still_purpose(purpose))
    }

    fn hovered_allowing(&self, own: bool) -> Option<&Window> {
        let [x, y] = self.pointer?;
        hit(
            self.windows.as_deref()?,
            [self.display[0] + x, self.display[1] + y],
            own,
        )
    }

    fn area(&self, purpose: unified::Purpose) -> Option<[f32; 4]> {
        area_rect(self.drag?, self.pointer?, self.size(), purpose)
    }

    /// The window, dragged area or display under the pointer. `None` while
    /// windows load or before a drag has positive area.
    pub(crate) fn target(&self, purpose: unified::Purpose) -> Option<CaptureTarget> {
        let at = self.global(self.pointer.unwrap_or([0.0, 0.0]));
        let target = match self.mode {
            Mode::Window => {
                self.windows.as_ref()?;
                Some(match self.hovered(purpose) {
                    Some(window) => CaptureTarget::Window { id: window.id },
                    None => CaptureTarget::Display { at },
                })
            }
            Mode::Area => {
                let rect = self.area(purpose)?;
                let [x, y] = self.global([rect[0], rect[1]]);
                Some(CaptureTarget::Area {
                    rect: [x, y, f64::from(rect[2]), f64::from(rect[3])],
                })
            }
            Mode::Screen | Mode::Iphone => Some(CaptureTarget::Display { at }),
        };
        target.map(|target| in_engine_units(target, self.scale))
    }

    /// What the capture shortcut records: what a click would, else (an
    /// area not yet dragged) the display, as Scrawl's shortcut does.
    pub(crate) fn shortcut(&self, purpose: unified::Purpose) -> Option<CaptureTarget> {
        self.target(purpose).or_else(|| {
            (self.mode == Mode::Area && self.drag.is_none()).then(|| {
                in_engine_units(
                    CaptureTarget::Display {
                        at: self.global(self.pointer.unwrap_or([0.0, 0.0])),
                    },
                    self.scale,
                )
            })
        })
    }
}

impl Scene {
    /// What shows for `aim`; an empty target closes onto `rest`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn at(aim: &Aim, rest: [f32; 2]) -> Self {
        Self::labelled(aim, rest, FULL_SCREEN, unified::Look::Classic)
    }

    /// [`Self::at`], labelling the whole display `screen`.
    pub(super) fn labelled(
        aim: &Aim,
        rest: [f32; 2],
        screen_label: &str,
        look: unified::Look,
    ) -> Self {
        Self::labelled_with(
            aim,
            rest,
            screen_label,
            look,
            unified::Purpose::Record,
            None,
            &mut Default::default(),
        )
    }

    fn labelled_with(
        aim: &Aim,
        rest: [f32; 2],
        screen_label: &str,
        look: unified::Look,
        purpose: unified::Purpose,
        cursor: Option<unified::Purpose>,
        layout: &mut badge_layout::BadgeLayout,
    ) -> Self {
        use std::borrow::Cow;
        let size = aim.size();
        let empty = [rest[0], rest[1], 0.0, 0.0];
        let screen = || (Kind::Screen, [0.0, 0.0, size[0], size[1]]);
        let (kind, target) = match aim.mode {
            Mode::Window if aim.windows.is_none() => (Kind::None, empty),
            Mode::Window => aim.hovered(purpose).map_or_else(screen, |window| {
                let [x, y, w, h] = window.frame;
                (
                    Kind::Window,
                    clip_rect([x - aim.display[0], y - aim.display[1], w, h], size),
                )
            }),
            Mode::Area => aim
                .area(purpose)
                .map_or((Kind::None, empty), |rect| (Kind::Area, rect)),
            Mode::Screen | Mode::Iphone => screen(),
        };
        // Unified Text draws its own compact "OCR" tag across all modes and
        // drags, so skip the floating pill (and the Area size / window label).
        let text_tag = cursor == Some(unified::Purpose::Text);
        let cursor_pos = (!text_tag && cursor.is_some() && kind != Kind::Area)
            .then_some(aim.pointer)
            .flatten();
        if text_tag || cursor_pos.is_some() {
            return Self {
                on: true,
                size,
                kind,
                target,
                badge: cursor_pos.map(|pointer| layout.cursor(pointer, size)),
            };
        }
        let label = match kind {
            Kind::None => None,
            Kind::Window => aim
                .hovered(purpose)
                .map(|w| Cow::Borrowed(w.label.as_str())),
            Kind::Area => Some(Cow::Owned(size_label(target[2], target[3]))),
            Kind::Screen => Some(Cow::Borrowed(screen_label)),
        };
        let (style, bh, px, gap) = match look {
            unified::Look::Classic => (BADGE_TEXT, BADGE_H, BADGE_PX, POINTER_GAP),
            unified::Look::Unified => unified::badge_metrics(kind),
        };
        let badge = label.map(|label| {
            let max = (size[0] - 2.0 * (BADGE_MARGIN + px) - 2.0).min(BADGE_MAX);
            let (text, width) = match kind {
                Kind::Area => layout.get_tabular(&label, style, max),
                _ => layout.get(&label, style, max),
            };
            let w = width + 2.0 * px;
            // An area is drawn only while a drag has a pointer.
            let anchor = match aim.pointer {
                Some(pointer) if kind == Kind::Area => Anchor::Pointer(pointer),
                _ => Anchor::Center,
            };
            let [x, y] = place_badge(target, [w, bh], size, anchor, gap);
            Badge {
                rect: [x, y, w, bh],
                // An area's size counts in place; a new window's name
                // crossfades.
                key: if kind == Kind::Area {
                    "size".into()
                } else {
                    text.to_owned()
                },
                text: text.to_owned(),
            }
        });
        Self {
            on: true,
            size,
            kind,
            target,
            badge,
        }
    }
}

// ─── The overlay ─────────────────────────────────────────────────────────────

/// The picker's visibility, enter/leave, and pick-handoff lifecycle.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lifecycle {
    /// Hidden: overlay is down, scene is off.
    Closed,
    /// Committed the hidden pose on a (new) display; fades in next poll
    /// (overlay is up, scene is off).
    Opening,
    /// Visible and taking pointer/drag input (overlay is up, scene is on).
    Open,
    /// A target was picked at `at`; waiting `hold` polls before starting the
    /// fade-out so the drag's instant commit does not land the fade at once
    /// (overlay is up, scene is still on, pointer input disabled).
    PickedHold { at: f64, hold: u8 },
    /// A target was picked at `at`; scene is off and fading out since
    /// `off_since` before hiding the overlay.
    PickedFade { at: f64, off_since: f64 },
    /// A target was picked at `at`; overlay is hidden, waiting up to
    /// [`RETRY_AFTER_S`] to reopen if no capture starts.
    PickedHidden { at: f64 },
    /// Dismissed; fading out since `since` before hiding the overlay.
    Closing { since: f64 },
}

impl Lifecycle {
    fn overlay_up(self) -> bool {
        !matches!(self, Self::Closed | Self::PickedHidden { .. })
    }

    fn is_picked(self) -> bool {
        matches!(
            self,
            Self::PickedHold { .. } | Self::PickedFade { .. } | Self::PickedHidden { .. }
        )
    }

    /// Whether the picker still holds its current mode (so the same `want`
    /// does not re-open it).
    fn keeps_mode(self) -> bool {
        !matches!(self, Self::Closed | Self::Closing { .. })
    }
}

/// The display actually under the picker. Keep its identity even if the
/// desktop is rearranged between the click and the export worker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PickerDisplay {
    pub(crate) id: u32,
    pub(crate) bounds: [f32; 4],
    pub(crate) target: CaptureTarget,
}

/// Shared snapshot published from the UI thread for the session tap / controller.
#[derive(Default)]
pub(super) struct PickerShared {
    /// What the capture shortcut records, for the capsule.
    pub(super) shortcut: Option<CaptureTarget>,
    /// Window under the pointer for Shift-to-Annotate when unified is active.
    pub(super) annotate: unified::AnnotateAim,
    /// Active picker display target (`CaptureTarget::Display { at }`) for Return.
    pub(super) display: Option<PickerDisplay>,
}

/// The picker overlay's state.
pub(crate) struct PickerState {
    /// What the capsule picks; `None` closes the picker.
    want: Option<Mode>,
    aim: Option<Aim>,
    /// The opening frames, shared with export for this picker session.
    frozen: Vec<FrozenDisplay>,
    scene: Scene,
    /// Where an empty target closes onto, and grows from.
    rest: [f32; 2],
    /// The camera's top-left, following the pointer without a re-render.
    camera: Live<[f32; 2]>,
    /// The badge last shown, kept while it fades, and how much it shows.
    /// Its fade is presentation-only, so it still fades in while a drag's
    /// instant commits move it.
    badge: Badge,
    badge_layout: badge_layout::BadgeLayout,
    badge_alpha: Live<f32>,
    /// Enter, active, pick-handoff, and exit lifecycle.
    lifecycle: Lifecycle,
    /// When it last looked for the pointer on another display.
    looked: f64,
    now: f64,
    /// Window lists asked for; a reply to an older one is dropped.
    loads: u64,
    /// Monotonic Screenshots session token staged on this overlay.
    pub(super) session_id: u64,
    /// Whether the unified bar's popup menu is currently open.
    pub(super) menu_open: bool,
    pub(super) shared: Arc<Mutex<PickerShared>>,
    act: Option<super::Act>,
    overlay: Option<OverlayHandle<PickerState>>,
    #[cfg(all(test, target_os = "macos"))]
    fixture: Option<Box<dyn presentation::Surface + Send + Sync>>,
    /// Draws a plain desktop with its windows under the picker (stills and
    /// clips).
    backdrop: bool,
    /// The whole display's badge.
    screen_label: &'static str,
    /// Whether this picker may list Hex's visible Capture History panel.
    allow_history: bool,
    /// The purpose of a classic picker; the unified bar carries its own.
    classic_purpose: unified::Purpose,
    /// Labs › Unified capture bar state; `None` draws the classic picker.
    pub(super) unified: Option<unified::Bar>,
    /// Whether the pointer cue (Record dot or OCR tag) is flipped left/up.
    pub(super) reticle_flip: [bool; 2],
    /// Where that bar rests on its display.
    pub(super) bar_place: bar_place::BarPlace,
}

impl PickerState {
    fn new() -> Self {
        Self {
            want: None,
            aim: None,
            frozen: Vec::new(),
            scene: Scene::default(),
            rest: [720.0, 450.0],
            camera: Live::new([0.0, 0.0]),
            badge: Badge::empty([720.0, 450.0]),
            badge_layout: Default::default(),
            badge_alpha: Live::new(0.0),
            lifecycle: Lifecycle::Closed,
            looked: f64::NEG_INFINITY,
            now: 0.0,
            loads: 0,
            session_id: 0,
            menu_open: false,
            shared: Arc::default(),
            act: None,
            overlay: None,
            #[cfg(all(test, target_os = "macos"))]
            fixture: None,
            backdrop: false,
            screen_label: FULL_SCREEN,
            allow_history: false,
            // Standalone pickers call set() without open_session; they are
            // the capture picker, so keep the recording area minimum.
            classic_purpose: unified::Purpose::Record,
            unified: None,
            reticle_flip: [false, false],
            bar_place: bar_place::BarPlace::default(),
        }
    }

    /// `aim` at rest, shown or (`on` false) closed, as a still or the start
    /// of a clip.
    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn still(aim: Aim, on: bool) -> Self {
        let mut state = Self::new();
        state.rest = aim.pointer.unwrap_or(state.rest);
        state.badge = Badge::empty(state.rest);
        state.want = on.then_some(aim.mode);
        state.aim = Some(aim);
        state.backdrop = true;
        state.restage();
        state.scene.on = on;
        state.lifecycle = if on {
            Lifecycle::Open
        } else {
            Lifecycle::Closed
        };
        if let Some([x, y]) = state.aim.as_ref().and_then(|aim| aim.pointer) {
            state.camera.set([x - CAMERA * 0.5, y - CAMERA * 0.5]);
        }
        state
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn set_act(&mut self, act: super::Act) {
        self.act = Some(act);
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn want(&mut self, mode: Option<Mode>) {
        self.want = mode;
    }

    /// Whether the scene shows, rather than fading out or gone.
    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn showing(&self) -> bool {
        self.scene.on
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn aim(&self) -> Option<&Aim> {
        self.aim.as_ref()
    }

    /// The frozen display to draw behind the picker now: a still shot of an
    /// area or the whole screen, on the display that froze.
    pub(super) fn frozen_display(&self) -> Option<&frozen::FrozenDisplay> {
        let aim = self.aim.as_ref()?;
        let (purpose, armed) = self
            .unified
            .as_ref()
            .map_or((unified::Purpose::Shot, false), |bar| {
                (bar.shown_purpose(), bar.timer_armed)
            });
        // Window mode falls back to a full-display shot over the desktop.
        let mode = if aim.mode == Mode::Window && aim.hovered(purpose).is_none() {
            Mode::Screen
        } else {
            aim.mode
        };
        self.frozen.iter().find(|frame| {
            frozen::shown(mode, purpose, armed, aim.display_id, frame.display_id)
                && frame.matches(aim.display)
        })
    }

    /// The active purpose: the unified bar's shown purpose, or the classic
    /// picker's opened purpose.
    pub(super) fn purpose(&self) -> unified::Purpose {
        self.unified
            .as_ref()
            .map_or(self.classic_purpose, unified::Bar::shown_purpose)
    }

    /// Moves the scene to the aim. True when it changed.
    fn restage(&mut self) -> bool {
        let Some(aim) = &self.aim else {
            return false;
        };
        let purpose = self.purpose();
        {
            let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            shared.shortcut = aim.shortcut(purpose);
            shared.display = aim.display_id.map(|id| PickerDisplay {
                id,
                bounds: aim.display,
                target: in_engine_units(
                    CaptureTarget::Display {
                        at: aim.global([aim.display[2] * 0.5, aim.display[3] * 0.5]),
                    },
                    aim.scale,
                ),
            });
            if aim.drag.is_none()
                && self.unified.as_ref().is_some_and(|b| !b.over)
                && aim.windows.is_some()
            {
                shared.annotate = match aim.hovered_allowing(false) {
                    Some(w) => unified::AnnotateAim::Window(w.id),
                    None => unified::AnnotateAim::Desktop,
                };
            }
        }
        let look = self.look();
        let cursor = self.unified.as_ref().and_then(unified::Bar::cursor_purpose);
        let mut scene = Scene::labelled_with(
            aim,
            self.rest,
            self.screen_label,
            look,
            purpose,
            cursor,
            &mut self.badge_layout,
        );
        if scene.kind == Kind::None && self.scene.kind != Kind::None {
            // The target closes onto the pointer, and grows from it next.
            self.rest = aim.pointer.unwrap_or(self.rest);
            scene = Scene::labelled_with(
                aim,
                self.rest,
                self.screen_label,
                look,
                purpose,
                cursor,
                &mut self.badge_layout,
            );
        }
        scene.on = self.scene.on;
        match &scene.badge {
            Some(badge) => {
                self.badge = badge.clone();
                self.badge_alpha.set(1.0);
            }
            None => {
                self.badge_alpha.set(0.0);
            }
        }
        let area = aim.mode == Mode::Area;
        let reticle_flip = if self.unified.is_some() && (area || purpose == unified::Purpose::Text)
        {
            reticle::flip_for_edge(purpose, area, aim.pointer, aim.drag, aim.size())
        } else {
            [false, false]
        };
        let flip_changed = reticle_flip != self.reticle_flip;
        self.reticle_flip = reticle_flip;
        if scene == self.scene && !flip_changed {
            return false;
        }
        self.scene = scene;
        true
    }

    /// The pointer moved over the picker.
    pub(crate) fn moved(&mut self, at: [f32; 2], tx: &mut Tx) {
        self.camera.set(self.pointer_offset(at));
        let Some(aim) = self.aim.as_mut().filter(|_| !self.lifecycle.is_picked()) else {
            tx.live_only();
            return;
        };
        let clamped = clamp_point(at, aim.size());
        if aim.pointer.replace(clamped) == Some(clamped) {
            tx.live_only();
            return;
        }
        let was_none = self.scene.kind == Kind::None;
        if self.restage() {
            // A new window springs to it; a drag follows the pointer.
            let drag = self.aim.as_ref().is_some_and(|aim| aim.drag.is_some());
            if drag || (was_none && self.scene.kind == Kind::None) {
                tx.instant();
            } else {
                tx.animated();
            }
        } else {
            tx.live_only();
        }
    }

    /// A press, drag, or release on the picker.
    pub(crate) fn dragged(&mut self, phase: Phase, at: [f32; 2], cancelled: bool, tx: &mut Tx) {
        if self.lifecycle != Lifecycle::Open {
            return;
        }
        let purpose = self.purpose();
        let Some(at) = self.aim.as_ref().map(|aim| clamp_point(at, aim.size())) else {
            return;
        };
        self.camera.set(self.pointer_offset(at));
        let Some(aim) = &mut self.aim else { return };
        let same = aim.pointer.replace(at) == Some(at) && aim.drag.is_some();
        match (aim.mode, phase) {
            (Mode::Area, Phase::Down) => {
                aim.drag = Some(at);
                self.rest = at;
                if let Some(bar) = &mut self.unified {
                    bar.over = false;
                }
                self.set_unified_drag(true);
                // The target lands at the press, closed, and opens with
                // the drag.
                tx.instant();
                self.restage();
            }
            (Mode::Area, Phase::Move) if same => tx.live_only(),
            (Mode::Area, Phase::Move) => {
                tx.instant();
                self.restage();
            }
            (Mode::Area, Phase::Up) => {
                let target = (!cancelled).then(|| aim.target(purpose)).flatten();
                match target {
                    Some(target) => {
                        // The release can arrive past the last move.
                        self.restage();
                        self.pick(target, tx);
                    }
                    None => {
                        // A cancelled or zero-area drag closes onto the release.
                        aim.drag = None;
                        self.set_unified_drag(false);
                        tx.animated();
                        self.restage();
                    }
                }
            }
            (_, Phase::Down) => {
                if let Some(target) = aim.target(purpose) {
                    self.pick(target, tx);
                }
            }
            _ => {}
        }
    }

    /// Records `target`: the picker fades and lets the pointer through
    /// while the capture starts.
    fn pick(&mut self, target: CaptureTarget, tx: &mut Tx) {
        if let Some(act) = &self.act {
            act(Action::Start(target));
        }
        self.picked();
        tx.wake_after(Duration::ZERO);
    }

    fn clear_shared(&self) {
        *self.shared.lock().unwrap_or_else(|e| e.into_inner()) = PickerShared::default();
    }

    fn picked(&mut self) {
        self.clear_shared();
        self.set_unified_drag(false);
        self.lifecycle = Lifecycle::PickedHold {
            at: self.now,
            hold: 2,
        };
        if let Some(surface) = self.surface() {
            surface.input(OverlayInput::None);
        }
    }

    fn surface(&self) -> Option<&dyn presentation::Surface> {
        #[cfg(all(test, target_os = "macos"))]
        if let Some(fixture) = &self.fixture {
            return Some(&**fixture);
        }
        self.overlay
            .as_ref()
            .map(|overlay| overlay as &dyn presentation::Surface)
    }

    /// Opens on the display under the pointer, or moves there: the hidden
    /// pose lands on it now and fades in next poll. True when it moved, so
    /// the poll commits that pose.
    fn place(&mut self, mode: Mode, tx: &mut Tx) -> bool {
        self.surface()
            .and_then(|s| s.pointer())
            .is_some_and(|(id, space, display, pointer)| {
                self.place_on_display(Some(id), &space, mode, display, pointer, tx)
            })
    }

    /// [`Self::place`] on `display`, a global frame, with the pointer at
    /// the global `pointer`.
    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn place_on(
        &mut self,
        mode: Mode,
        display: [f32; 4],
        pointer: [f32; 2],
        tx: &mut Tx,
    ) -> bool {
        let space = crate::capture_host::DisplaySpace::default();
        self.place_on_display(None, &space, mode, display, pointer, tx)
    }

    /// `display` and `pointer` are global points at `space`'s scale.
    fn place_on_display(
        &mut self,
        display_id: Option<u32>,
        space: &crate::capture_host::DisplaySpace,
        mode: Mode,
        display: [f32; 4],
        pointer: [f32; 2],
        tx: &mut Tx,
    ) -> bool {
        let fresh = self.aim.as_ref().is_none_or(|aim| {
            aim.display_id != display_id || aim.display != display || aim.scale != space.scale
        });
        if !fresh {
            return false;
        }
        // Windows listed at another display's scale are in other points.
        let windows = self
            .aim
            .take()
            .filter(|aim| aim.scale == space.scale)
            .and_then(|aim| aim.windows);
        let pointer = [pointer[0] - display[0], pointer[1] - display[1]];
        self.rest = pointer;
        self.badge = Badge::empty(pointer);
        self.aim = Some(Aim {
            mode,
            display,
            display_id,
            windows,
            pointer: Some(pointer),
            drag: None,
            scale: space.scale,
        });
        self.camera.set(self.pointer_offset(pointer));
        if (mode == Mode::Window || self.unified.is_some())
            && self.aim.as_ref().is_some_and(|a| a.windows.is_none())
        {
            self.load_windows();
        }
        if let Some(surface) = self.surface() {
            surface.place(space, display);
        }
        // On another display it starts over: hidden there now, fading in
        // next poll.
        self.set_unified_drag(false);
        self.reset_unified_over();
        self.place_bar(display_id, display);
        self.scene.on = self.unified.is_some();
        self.restage();
        self.lifecycle = if self.unified.is_some() {
            Lifecycle::Open
        } else {
            Lifecycle::Opening
        };
        self.looked = self.now;
        tx.instant();
        tx.wake_after(Duration::ZERO);
        true
    }

    /// Asks for the windows, off the main thread.
    fn load_windows(&mut self) {
        self.loads += 1;
        let load = self.loads;
        let Some(overlay) = self.overlay.clone() else {
            return;
        };
        let scale = self
            .aim
            .as_ref()
            .map_or_else(crate::capture_host::pixels_per_point, |aim| aim.scale);
        let own_window = windows::history_id(self.allow_history);
        let spawned = std::thread::Builder::new()
            .name("capture-picker-windows".into())
            .spawn(move || {
                let targets = windows::targets(own_window);
                let windows = picker_windows(&targets, scale, own_window);
                overlay.update(move |s, tx| {
                    if s.loads != load {
                        return;
                    }
                    if let Some(aim) = &mut s.aim {
                        aim.windows = Some(windows);
                        if s.restage() {
                            tx.animated();
                        }
                    }
                });
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not list windows for the capture picker");
        }
    }

    /// Follows the capsule: opens, changes mode, or closes.
    fn follow(&mut self, tx: &mut Tx) -> bool {
        let want = self.want;
        // A pick keeps its mode while the capture starts, so the picker
        // doesn't open again under it.
        let have = self
            .aim
            .as_ref()
            .map(|aim| aim.mode)
            .filter(|_| self.lifecycle.keeps_mode());
        // A classic open can be cancelled before the first placement poll,
        // when both want and have are already None.
        if want.is_none() {
            self.frozen.clear();
        }
        if want == have {
            return false;
        }
        self.set_unified_drag(false);
        match want {
            Some(Mode::Iphone) | None => {
                if let Some(surface) = self.surface() {
                    surface.input(OverlayInput::None);
                }
                self.clear_shared();
                self.reset_unified_over();
                self.bar_act(unified::BarAction::Dock(None));
                self.bar_place.forget_claim();
                // Keep `self.bar_place` intact during `Closing` so the bar fades
                // out in place instead of springing up into the menu bar / notch;
                // `poll` resets `bar_place` once the overlay hides.
                self.scene.on = false;
                self.lifecycle = match self.lifecycle {
                    Lifecycle::Closed | Lifecycle::PickedHidden { .. } => Lifecycle::Closed,
                    Lifecycle::PickedFade { off_since, .. } => {
                        Lifecycle::Closing { since: off_since }
                    }
                    Lifecycle::Closing { since } => Lifecycle::Closing { since },
                    Lifecycle::Opening | Lifecycle::Open | Lifecycle::PickedHold { .. } => {
                        Lifecycle::Closing { since: self.now }
                    }
                };
                if let Some(aim) = &mut self.aim {
                    aim.drag = None;
                }
                if self.surface().is_some() {
                    self.aim = None;
                }
                true
            }
            Some(mode) => {
                let needs_open = have.is_none()
                    || matches!(
                        self.lifecycle,
                        Lifecycle::PickedFade { .. } | Lifecycle::PickedHidden { .. }
                    );
                if needs_open && self.surface().is_some() {
                    self.aim = None;
                    if self.place(mode, tx)
                        && let Some(surface) = self.surface()
                    {
                        surface.input(OverlayInput::All);
                    }
                    return true;
                }
                if let Some(surface) = self.surface() {
                    surface.input(OverlayInput::All);
                }
                let was = self.aim.as_ref().map(|aim| aim.mode);
                if (mode == Mode::Window && was != Some(Mode::Window))
                    || (self.unified.is_some()
                        && self.aim.as_ref().is_some_and(|a| a.windows.is_none()))
                {
                    self.load_windows();
                }
                if needs_open {
                    if let Some(display) = self.aim.as_ref().map(|aim| aim.display) {
                        // Headless: the display stays.
                        self.place_bar(None, display);
                        if let Some(aim) = &mut self.aim {
                            aim.mode = mode;
                            aim.drag = None;
                        }
                        if let Some(pointer) = self.aim.as_ref().and_then(|a| a.pointer) {
                            self.camera.set(self.pointer_offset(pointer));
                        }
                        self.scene.on = self.unified.is_some();
                        self.restage();
                        self.lifecycle = if self.unified.is_some() {
                            Lifecycle::Open
                        } else {
                            Lifecycle::Opening
                        };
                        tx.instant();
                        tx.wake_after(Duration::ZERO);
                    }
                    return true;
                }
                if matches!(self.lifecycle, Lifecycle::PickedHold { .. }) {
                    self.lifecycle = Lifecycle::Open;
                }
                if let Some(aim) = &mut self.aim {
                    aim.mode = mode;
                    aim.drag = None;
                }
                if let Some(pointer) = self.aim.as_ref().and_then(|a| a.pointer) {
                    self.camera.set(self.pointer_offset(pointer));
                }
                self.restage();
                tx.animated();
                true
            }
        }
    }
}

/// The display under the pointer: its id, where overlays go on it, and its
/// global frame and the pointer in global points at its scale.
fn pointer_display() -> Option<(u32, crate::capture_host::DisplaySpace, [f32; 4], [f32; 2])> {
    use scrawl_capture::screens;
    let pointer = screens::pointer()?;
    let displays = screens::displays();
    let display = &displays[screens::index_at(&displays, pointer)?];
    let [x, y, w, h] = display.frame;
    let space = crate::capture_host::display_space_at(x + w / 2.0, y + h / 2.0);
    let scale = space.scale;
    Some((
        display.id,
        space,
        display.frame.map(|v| (v / scale) as f32),
        pointer.map(|v| (v / scale) as f32),
    ))
}

/// `target`, picked in global points, in the engine's units, `scale` of
/// them per point.
fn in_engine_units(target: CaptureTarget, scale: f64) -> CaptureTarget {
    match target {
        CaptureTarget::Display { at } => CaptureTarget::Display {
            at: at.map(|v| v * scale),
        },
        CaptureTarget::Area { rect } => CaptureTarget::Area {
            rect: rect.map(|v| v * scale),
        },
        target => target,
    }
}

pub(crate) fn poll(s: &mut PickerState, now: f64, tx: &mut Tx) -> bool {
    s.now = now;
    let was_shown = s.lifecycle.overlay_up();
    let mut changed = s.follow(tx);
    match s.lifecycle {
        Lifecycle::Opening if !changed => {
            // The hidden pose is on screen: fade in from it.
            s.lifecycle = Lifecycle::Open;
            s.scene.on = true;
            changed = true;
        }
        Lifecycle::PickedHold { at, hold } => {
            let next = hold.saturating_sub(1);
            if next == 0 {
                s.lifecycle = Lifecycle::PickedFade { at, off_since: now };
                s.scene.on = false;
                changed = true;
            } else {
                s.lifecycle = Lifecycle::PickedHold { at, hold: next };
                tx.wake_after(Duration::ZERO);
            }
        }
        _ => {}
    }
    match s.lifecycle {
        Lifecycle::PickedHold { at, .. }
        | Lifecycle::PickedFade { at, .. }
        | Lifecycle::PickedHidden { at } => {
            if s.aim.is_some() && now - at >= RETRY_AFTER_S {
                s.lifecycle = Lifecycle::Open;
                s.scene.on = true;
                if let Some(surface) = s.surface() {
                    surface.input(OverlayInput::All);
                }
                changed = true;
            } else {
                tx.wake_after(Duration::from_secs_f64((at + RETRY_AFTER_S - now).max(0.0)));
            }
        }
        _ => {}
    }
    // It follows the pointer to another display, between drags.
    if s.surface().is_some()
        && s.lifecycle == Lifecycle::Open
        && !s.unified_menu_open()
        && let Some(aim) = &s.aim
        && aim.drag.is_none()
    {
        let mode = aim.mode;
        if now - s.looked >= DISPLAY_EVERY.as_secs_f64() {
            s.looked = now;
            let crossed = s.place(mode, tx);
            changed |= crossed;
            // The bar steps below a capsule that came up in its place.
            if !crossed && s.dock_bar() {
                tx.animated();
                changed = true;
            }
        }
        tx.wake_after(DISPLAY_EVERY);
    }

    match s.lifecycle {
        Lifecycle::PickedFade { at, off_since } => {
            let leaving = off_since + HIDE_AFTER_S - now;
            if leaving > 0.0 {
                tx.wake_after(Duration::from_secs_f64(leaving));
            } else {
                s.lifecycle = Lifecycle::PickedHidden { at };
            }
        }
        Lifecycle::Closing { since } => {
            let leaving = since + HIDE_AFTER_S - now;
            if leaving > 0.0 {
                tx.wake_after(Duration::from_secs_f64(leaving));
            } else {
                s.lifecycle = Lifecycle::Closed;
            }
        }
        _ => {}
    }
    let shown = s.lifecycle.overlay_up();
    if was_shown != shown {
        if !shown {
            s.bar_place = bar_place::BarPlace::default();
        }
        if let Some(surface) = s.surface() {
            surface.visible(shown);
            if !shown && (s.want.is_none() || s.want == Some(Mode::Iphone)) {
                s.aim = None;
            }
        }
    }
    changed
}

/// The display the picker opens on. Rune reads a rect from its display's
/// top-left, at that display's scale: each placement then moves the overlay
/// to the display it covers (`DisplaySpace`), with the rect from that
/// display's top-left, so a display of another scale draws at its own.
pub(super) const DISPLAY: rune::DisplayTarget = rune::DisplayTarget::Primary;

/// Where the picker covers `display`, a frame in its display's points.
pub(super) fn placement(display: [f32; 4]) -> rune::OverlayPlacement {
    rune::OverlayPlacement::Rect {
        x: display[0],
        y: display[1],
        width: display[2],
        height: display[3],
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PickerKind {
    Annotate,
    #[cfg(target_os = "macos")]
    Screenshot,
}

impl PickerKind {
    fn allows_capture_history(self) -> bool {
        match self {
            Self::Annotate => false,
            #[cfg(target_os = "macos")]
            Self::Screenshot => true,
        }
    }

    fn policy(self) -> (rune::OverlayOptions, Option<isize>) {
        let options = rune::OverlayOptions {
            placement: Some(rune::OverlayPlacement::FullScreen),
            display: DISPLAY,
            level: rune::OverlayLevel::AboveStatus,
            input: OverlayInput::All,
            keys: rune::KeyPolicy::None,
            ..Default::default()
        };
        let level = match self {
            // Stay below the capsule so its chips still take clicks.
            Self::Annotate => None,
            // Above native popup menus (101) and help windows (200).
            #[cfg(target_os = "macos")]
            Self::Screenshot => Some(201),
        };
        (options, level)
    }
}

/// Which picker an overlay is: its window's name, whether recordings see
/// it, whether it's made at launch, and who learns its window number.
pub(crate) struct PickerRole {
    pub(crate) kind: PickerKind,
    pub(crate) name: &'static str,
    /// The whole display's badge.
    pub(crate) screen_label: &'static str,
    pub(crate) exclude_from_capture: bool,
    pub(crate) prewarm: bool,
    pub(crate) created: fn(u32),
}

/// The picker overlay, as the app and the capsule hold it.
#[derive(Clone)]
pub(crate) struct PickerOverlay {
    overlay: OverlayHandle<PickerState>,
    shared: Arc<Mutex<PickerShared>>,
    /// Where a Linux window pick goes: straight to the portal's own picker.
    #[cfg(target_os = "linux")]
    act: super::Act,
}

impl PickerOverlay {
    /// Adds the overlay, hidden, holding no GPU surface while hidden, nor on
    /// macOS and Windows a window. `act` starts what it picks; it runs on
    /// the main thread, so it must only hand the action on.
    pub(crate) fn install<S: 'static>(
        app: &mut rune::App<S>,
        act: impl Fn(Action) + Send + Sync + 'static,
    ) -> Self {
        Self::install_as(
            app,
            act,
            PickerRole {
                kind: PickerKind::Annotate,
                name: "Hex capture picker",
                screen_label: crate::desktop::i18n::tr("Full screen · Click to record"),
                exclude_from_capture: !crate::capture_host::own_windows_recorded(),
                prewarm: true,
                created: |window| {
                    crate::capture_host::exclude_window(
                        crate::capture_host::OwnWindow::Picker,
                        window,
                    );
                },
            },
        )
    }

    /// [`Self::install`] as another picker: the screenshot one has its own
    /// window, kept out of every capture.
    pub(crate) fn install_as<S: 'static>(
        app: &mut rune::App<S>,
        act: impl Fn(Action) + Send + Sync + 'static,
        role: PickerRole,
    ) -> Self {
        use rune::OverlaySpec;
        let created = role.created;
        #[cfg(target_os = "windows")]
        let name = role.name;
        let (mut options, level) = role.kind.policy();
        options.exclude_from_capture = role.exclude_from_capture;
        options.prewarm = role.prewarm;
        let spec = OverlaySpec::new(role.name, (1440.0, 900.0), view).options(options);
        let spec = match level {
            Some(level) => spec.macos_level(level),
            None => spec,
        };
        let spec = spec
            .release_gpu_when_hidden()
            .poll(poll)
            .on_created(move |c| {
                #[cfg(target_os = "windows")]
                crate::windows::full_screen::mark_overlay(name);
                if let Some(window) = c.window_number {
                    created(window);
                }
            });
        let mut state = PickerState::new();
        state.screen_label = role.screen_label;
        state.allow_history = role.kind.allows_capture_history();
        let act: super::Act = Arc::new(act);
        state.act = Some(act.clone());
        let shared = state.shared.clone();
        let overlay = app.overlay(spec, state);
        let handle = overlay.clone();
        overlay.update(move |s, _| s.overlay = Some(handle));
        #[cfg(not(target_os = "linux"))]
        drop(act);
        Self {
            overlay,
            shared,
            #[cfg(target_os = "linux")]
            act,
        }
    }

    #[cfg_attr(target_os = "linux", allow(dead_code))]
    /// Lets screen recordings see the picker, or keeps it out.
    pub(crate) fn show_in_recordings(&self, shown: bool) {
        self.overlay.set_exclude_from_capture(!shown);
    }

    /// Shows the picker for `mode`, or closes it; safe from any thread.
    pub(crate) fn set(&self, mode: Option<Mode>) {
        // Wayland lists no windows to pick from: the portal's picker does.
        #[cfg(target_os = "linux")]
        if mode == Some(Mode::Window) {
            (self.act)(Action::Start(CaptureTarget::Window { id: 0 }));
            return;
        }
        // On Wayland without layer-shell (GNOME) the picker takes clicks, so
        // it floats on XWayland only by Labs › Annotate on GNOME, decided at
        // each show like the capsule's.
        #[cfg(target_os = "linux")]
        if mode.is_some() {
            self.overlay
                .set_xwayland_input(crate::linux::annotate_overlays::on_xwayland());
        }
        self.overlay.update(move |s, tx| {
            s.want = mode;
            tx.wake_after(Duration::ZERO);
        });
    }

    /// The capsule's Record, or the capture shortcut while it picks,
    /// records what the picker shows, as a click would.
    pub(crate) fn resolve(&self, action: Action) -> Action {
        match action {
            Action::Record(Mode::Window | Mode::Area | Mode::Screen) => {
                self.take_shortcut().map_or(action, Action::Start)
            }
            action => action,
        }
    }

    /// What the capture shortcut records now, and the picker fades as a
    /// click's pick would. `None` while windows load.
    fn take_shortcut(&self) -> Option<CaptureTarget> {
        let target = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .shortcut;
        if target.is_some() {
            self.overlay.update(|s, tx| {
                s.picked();
                tx.wake_after(Duration::ZERO);
            });
        }
        target
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn windows() -> Vec<Window> {
        vec![
            Window {
                id: 1,
                frame: [120.0, 90.0, 520.0, 340.0],
                label: "Brave Browser — example.com".into(),
                own: false,
            },
            Window {
                id: 2,
                frame: [420.0, 240.0, 460.0, 300.0],
                label: "Zed — hex".into(),
                own: false,
            },
        ]
    }

    pub(crate) fn aim(mode: Mode, pointer: [f32; 2]) -> Aim {
        Aim {
            mode,
            display: [0.0, 0.0, 960.0, 600.0],
            display_id: Some(1),
            windows: Some(windows()),
            pointer: Some(pointer),
            drag: None,
            scale: 1.0,
        }
    }

    #[test]
    fn a_window_is_labelled_by_its_app_and_title() {
        let f = [0.0, 0.0, 800.4, 600.0];
        assert_eq!(window_label(Some("Zed"), Some("hex"), f), "Zed — hex");
        assert_eq!(window_label(Some("Finder"), Some("Finder"), f), "Finder");
        assert_eq!(window_label(Some("Finder"), Some(""), f), "Finder");
        assert_eq!(window_label(None, Some("x"), f), "800 × 600");
    }

    #[test]
    fn the_front_most_window_under_the_pointer_is_the_target() {
        let windows = windows();
        assert_eq!(window_at(&windows, [500.0, 300.0]).map(|w| w.id), Some(1));
        assert_eq!(window_at(&windows, [800.0, 500.0]).map(|w| w.id), Some(2));
        assert!(window_at(&windows, [20.0, 20.0]).is_none());
    }

    #[test]
    fn area_limits_preserve_tiny_stills_and_snap_only_short_recording_axes() {
        let size = [960.0, 600.0];
        assert_eq!(
            area_rect([100.0, 100.0], [40.0, 400.0], size, unified::Purpose::Shot),
            Some([40.0, 100.0, 60.0, 300.0])
        );
        assert_eq!(
            area_rect(
                [900.0, 500.0],
                [1200.0, 700.0],
                size,
                unified::Purpose::Shot
            ),
            Some([900.0, 500.0, 60.0, 100.0])
        );
        for purpose in [unified::Purpose::Shot, unified::Purpose::Text] {
            assert_eq!(
                area_rect([100.0, 100.0], [100.5, 100.25], size, purpose),
                Some([100.0, 100.0, 0.5, 0.25])
            );
            assert_eq!(
                area_rect([100.0, 100.0], [100.0, 130.0], size, purpose),
                None,
                "a zero-width drag is a click"
            );
            assert_eq!(
                area_rect([100.0, 100.0], [100.0, 100.0], size, purpose),
                None,
                "a zero-area click picks nothing"
            );
        }
        assert_eq!(
            area_rect(
                [100.0, 100.0],
                [135.0, 400.0],
                size,
                unified::Purpose::Record
            ),
            Some([100.0, 100.0, 36.0, 300.0])
        );
        assert_eq!(
            area_rect(
                [100.0, 100.0],
                [136.0, 136.0],
                size,
                unified::Purpose::Record
            ),
            Some([100.0, 100.0, 36.0, 36.0])
        );
        assert_eq!(
            area_rect(
                [200.0, 100.0],
                [120.0, 99.0],
                size,
                unified::Purpose::Record
            ),
            Some([120.0, 64.0, 80.0, 36.0])
        );
    }

    #[test]
    fn recording_area_limits_shift_inside_each_corner() {
        for (from, to, origin) in [
            ([1., 1.], [0., 0.], [0., 0.]),
            ([959., 1.], [960., 0.], [924., 0.]),
            ([1., 599.], [0., 600.], [0., 564.]),
            ([959., 599.], [960., 600.], [924., 564.]),
        ] {
            assert_eq!(
                area_rect(from, to, [960., 600.], unified::Purpose::Record),
                Some([origin[0], origin[1], 36., 36.])
            );
        }
    }

    #[test]
    fn the_badge_stays_on_the_display() {
        let size = [960.0, 600.0];
        let area = [100.0, 100.0, 200.0, 100.0];
        let badge = [80.0, 22.0];
        // Beside the pointer, outside the area, whichever corner it drags.
        assert_eq!(
            place_badge(
                area,
                badge,
                size,
                Anchor::Pointer([300.0, 200.0]),
                POINTER_GAP
            ),
            [314.0, 214.0]
        );
        assert_eq!(
            place_badge(
                [200.0, 100.0, 200.0, 100.0],
                badge,
                size,
                Anchor::Pointer([200.0, 100.0]),
                POINTER_GAP
            ),
            [106.0, 64.0]
        );
        // A side with no room takes the other.
        assert_eq!(
            place_badge(
                area,
                badge,
                size,
                Anchor::Pointer([100.0, 100.0]),
                POINTER_GAP
            ),
            [114.0, 64.0]
        );
        // Flipped inward at the display's edges.
        assert_eq!(
            place_badge(
                [0.0, 0.0, 960.0, 600.0],
                badge,
                size,
                Anchor::Pointer([960.0, 600.0]),
                POINTER_GAP
            ),
            [866.0, 564.0]
        );
        assert_eq!(
            place_badge(
                [0.0, 0.0, 40.0, 40.0],
                badge,
                size,
                Anchor::Center,
                POINTER_GAP
            ),
            [8.0, 9.0]
        );
    }

    #[test]
    fn a_click_records_the_window_under_it_or_its_display() {
        let purpose = unified::Purpose::Shot;
        let on = aim(Mode::Window, [500.0, 300.0]);
        assert_eq!(on.target(purpose), Some(CaptureTarget::Window { id: 1 }));
        let off = Aim {
            display: [1440.0, -200.0, 960.0, 600.0],
            pointer: Some([20.0, 30.0]),
            windows: Some(Vec::new()),
            ..aim(Mode::Window, [0.0, 0.0])
        };
        assert_eq!(
            off.target(purpose),
            Some(CaptureTarget::Display {
                at: [1460.0, -170.0]
            })
        );
        let loading = Aim {
            windows: None,
            ..on
        };
        assert_eq!(loading.target(purpose), None);
    }

    #[test]
    fn an_area_records_once_dragged_and_the_shortcut_records_the_display_before() {
        let purpose = unified::Purpose::Shot;
        let mut area = aim(Mode::Area, [300.0, 200.0]);
        assert_eq!(area.target(purpose), None);
        assert_eq!(
            area.shortcut(purpose),
            Some(CaptureTarget::Display { at: [300.0, 200.0] })
        );
        area.drag = Some([100.0, 120.0]);
        assert_eq!(
            area.target(purpose),
            Some(CaptureTarget::Area {
                rect: [100.0, 120.0, 200.0, 80.0]
            })
        );
        assert_eq!(area.shortcut(purpose), area.target(purpose));
    }

    #[test]
    fn the_scene_shows_the_window_the_screen_or_the_drag() {
        let rest = [0.0, 0.0];
        let window = Scene::at(&aim(Mode::Window, [500.0, 300.0]), rest);
        assert_eq!(
            (window.kind, window.target),
            (Kind::Window, [120.0, 90.0, 520.0, 340.0])
        );
        let badge = window.badge.unwrap();
        assert_eq!(badge.text, "Brave Browser — example.com");
        // Centred on the window.
        assert!((badge.rect[0] + badge.rect[2] * 0.5 - 380.0).abs() < 0.5);

        let desk = Scene::at(&aim(Mode::Window, [20.0, 20.0]), rest);
        assert_eq!(
            (desk.kind, desk.target),
            (Kind::Screen, [0.0, 0.0, 960.0, 600.0])
        );
        assert_eq!(desk.badge.unwrap().text, FULL_SCREEN);

        let mut area = aim(Mode::Area, [300.0, 200.0]);
        let idle = Scene::at(&area, [300.0, 200.0]);
        assert_eq!(
            (idle.kind, idle.target, idle.badge),
            (Kind::None, [300.0, 200.0, 0.0, 0.0], None)
        );
        area.drag = Some([100.0, 120.0]);
        let drag = Scene::at(&area, rest);
        assert_eq!(drag.badge.unwrap().text, "200 × 80");
    }

    #[test]
    fn a_window_off_the_display_edge_is_clipped_to_it() {
        let mut aim = aim(Mode::Window, [100.0, 100.0]);
        aim.windows = Some(vec![Window {
            id: 3,
            frame: [-200.0, 50.0, 400.0, 300.0],
            label: "Notes".into(),
            own: false,
        }]);
        let scene = Scene::at(&aim, [0.0, 0.0]);
        assert_eq!(scene.target, [0.0, 50.0, 200.0, 300.0]);
    }

    #[test]
    fn only_the_exact_history_window_id_is_marked_own() {
        let target = |id| scrawl_capture::model::TargetInfo {
            mode: scrawl_capture::model::CaptureMode::Window,
            app: Some("Hex".into()),
            bundle_id: Some("anomaly.hex".into()),
            window_title: Some("Hex screenshot history".into()),
            window_id: Some(id),
            display_id: 1,
            frame: scrawl_capture::screens::with_scale([0.0, 0.0, 1140.0, 760.0], 1.0),
        };
        let targets = [target(40), target(41)];
        let windows = picker_windows(&targets, 1.0, Some(40));
        assert_eq!(
            windows.iter().map(|w| (w.id, w.own)).collect::<Vec<_>>(),
            vec![(40, true), (41, false)]
        );
        assert_eq!(windows[0].frame, [0.0, 0.0, 1140.0, 760.0]);
        assert!(picker_windows(&targets, 1.0, None).iter().all(|w| !w.own));
        assert!(
            picker_windows(&targets, 1.0, Some(99))
                .iter()
                .all(|w| !w.own)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_the_screenshot_picker_allows_capture_history() {
        assert!(PickerKind::Screenshot.allows_capture_history());
        assert!(!PickerKind::Annotate.allows_capture_history());
    }

    #[test]
    fn cached_capture_history_is_a_window_target_only_for_stills() {
        let history = Window {
            id: 9,
            frame: [50.0, 40.0, 600.0, 400.0],
            label: "Hex — Hex screenshot history".into(),
            own: true,
        };
        let mut state = PickerState::new();
        state.aim = Some(aim(Mode::Window, [300.0, 200.0]));
        state.aim.as_mut().unwrap().windows = Some(vec![history]);
        state.classic_purpose = unified::Purpose::Shot;
        state.restage();
        assert_eq!(
            state.aim.as_ref().unwrap().target(state.purpose()),
            Some(CaptureTarget::Window { id: 9 })
        );
        assert_eq!(state.scene.kind, Kind::Window);
        state.classic_purpose = unified::Purpose::Text;
        state.restage();
        assert_eq!(
            state.aim.as_ref().unwrap().target(state.purpose()),
            Some(CaptureTarget::Window { id: 9 })
        );
        state.classic_purpose = unified::Purpose::Record;
        state.restage();
        assert_eq!(
            state.aim.as_ref().unwrap().target(state.purpose()),
            Some(CaptureTarget::Display { at: [300.0, 200.0] })
        );
        assert_eq!(state.scene.kind, Kind::Screen);
        assert_eq!(
            state.shared.lock().unwrap().shortcut,
            Some(CaptureTarget::Display { at: [300.0, 200.0] })
        );
        assert!(
            state
                .aim
                .as_ref()
                .unwrap()
                .hovered_allowing(false)
                .is_none()
        );
        assert!(
            window_at(
                state.aim.as_ref().unwrap().windows.as_deref().unwrap(),
                [300.0, 200.0]
            )
            .is_none()
        );
    }
}
