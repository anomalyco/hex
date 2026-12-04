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

pub(crate) mod bar_place;
pub(crate) mod unified;
mod unified_bar;
#[cfg(all(test, target_os = "macos"))]
mod unified_tests;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::{
    Cursor, Cx, El, Live, OverlayHandle, OverlayInput, Phase, Spring, TextStyle, Transition, Tx,
    el, row, text,
};

use super::flow::{Action, Mode};
use super::surface::{ellipsize, measure};
use crate::capture_host::CaptureTarget;
use crate::rune_ui::controls::Paint;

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
/// How far the dim reaches past the target: past any display's far corner.
const REACH: f32 = 8192.0;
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
/// The smallest area the picker records, points a side.
pub(crate) const MIN_AREA_SIDE: f32 = 36.0;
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
}

impl Window {
    pub(super) fn from_target(target: &scrawl_capture::model::TargetInfo) -> Option<Self> {
        let f = target.frame;
        let scale = crate::capture_host::pixels_per_point();
        let frame = [f.x, f.y, f.width, f.height].map(|v| (v / scale) as f32);
        Some(Self {
            id: target.window_id?,
            label: window_label(target.app.as_deref(), target.window_title.as_deref(), frame),
            frame,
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

/// The front-most window holding `p`; `windows` run front to back.
pub(crate) fn window_at(windows: &[Window], [x, y]: [f32; 2]) -> Option<&Window> {
    windows.iter().find(|w| {
        let [wx, wy, ww, wh] = w.frame;
        x >= wx && x <= wx + ww && y >= wy && y <= wy + wh
    })
}

fn clamp_point([x, y]: [f32; 2], [w, h]: [f32; 2]) -> [f32; 2] {
    [x.clamp(0.0, w), y.clamp(0.0, h)]
}

/// The rect between a drag's ends, kept on the display.
fn drag_rect(a: [f32; 2], b: [f32; 2], size: [f32; 2]) -> [f32; 4] {
    let [a, b] = [a, b].map(|p| clamp_point(p, size));
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        (a[0] - b[0]).abs(),
        (a[1] - b[1]).abs(),
    ]
}

/// A dragged area in the display's points, if it's big enough to record.
pub(crate) fn area_rect(a: [f32; 2], b: [f32; 2], size: [f32; 2]) -> Option<[f32; 4]> {
    let rect = drag_rect(a, b, size);
    (rect[2] >= MIN_AREA_SIDE && rect[3] >= MIN_AREA_SIDE).then_some(rect)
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
    /// Over windows, a camera stands in for the pointer.
    pub(crate) camera: bool,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            on: false,
            size: [1440.0, 900.0],
            kind: Kind::None,
            target: [720.0, 450.0, 0.0, 0.0],
            badge: None,
            camera: false,
        }
    }
}

/// Where the picker is: what it picks, on which display, over what.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Aim {
    pub(crate) mode: Mode,
    /// The display, in global points.
    pub(crate) display: [f32; 4],
    /// Front to back, in global points; `None` while they load.
    pub(crate) windows: Option<Vec<Window>>,
    /// The pointer and a drag's start, in the display's points.
    pub(crate) pointer: Option<[f32; 2]>,
    pub(crate) drag: Option<[f32; 2]>,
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

    /// The window under the pointer, in global points.
    fn hovered(&self) -> Option<&Window> {
        let [x, y] = self.pointer?;
        window_at(
            self.windows.as_deref()?,
            [self.display[0] + x, self.display[1] + y],
        )
    }

    /// What a click (or the capture shortcut) records now: the window under
    /// the pointer (on none, its display), a dragged area big enough to
    /// record, or the display. `None` while windows load, or for an area
    /// with no drag.
    pub(crate) fn target(&self) -> Option<CaptureTarget> {
        let at = self.global(self.pointer.unwrap_or([0.0, 0.0]));
        let target = match self.mode {
            Mode::Window => {
                self.windows.as_ref()?;
                Some(match self.hovered() {
                    Some(window) => CaptureTarget::Window { id: window.id },
                    None => CaptureTarget::Display { at },
                })
            }
            Mode::Area => {
                let rect = area_rect(self.drag?, self.pointer?, self.size())?;
                let [x, y] = self.global([rect[0], rect[1]]);
                Some(CaptureTarget::Area {
                    rect: [x, y, f64::from(rect[2]), f64::from(rect[3])],
                })
            }
            Mode::Screen | Mode::Iphone => Some(CaptureTarget::Display { at }),
        };
        target.map(in_engine_units)
    }

    /// What the capture shortcut records: what a click would, else (an
    /// area not yet dragged) the display, as Scrawl's shortcut does.
    pub(crate) fn shortcut(&self) -> Option<CaptureTarget> {
        self.target().or_else(|| {
            (self.mode == Mode::Area).then(|| {
                in_engine_units(CaptureTarget::Display {
                    at: self.global(self.pointer.unwrap_or([0.0, 0.0])),
                })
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
        let size = aim.size();
        let empty = [rest[0], rest[1], 0.0, 0.0];
        let screen = || (Kind::Screen, [0.0, 0.0, size[0], size[1]]);
        let (kind, target) = match aim.mode {
            Mode::Window if aim.windows.is_none() => (Kind::None, empty),
            Mode::Window => aim.hovered().map_or_else(screen, |window| {
                let [x, y, w, h] = window.frame;
                (
                    Kind::Window,
                    clip_rect([x - aim.display[0], y - aim.display[1], w, h], size),
                )
            }),
            Mode::Area => match (aim.drag, aim.pointer) {
                (Some(a), Some(b)) => (Kind::Area, drag_rect(a, b, size)),
                _ => (Kind::None, empty),
            },
            Mode::Screen | Mode::Iphone => screen(),
        };
        let label = match kind {
            Kind::None => None,
            Kind::Window => aim.hovered().map(|w| w.label.clone()),
            Kind::Area => Some(size_label(target[2], target[3])),
            Kind::Screen => Some(screen_label.to_owned()),
        };
        let (style, bh, px, gap) = match look {
            unified::Look::Classic => (BADGE_TEXT, BADGE_H, BADGE_PX, POINTER_GAP),
            unified::Look::Unified => unified::badge_metrics(kind),
        };
        let badge = label.map(|label| {
            let max = (size[0] - 2.0 * (BADGE_MARGIN + px) - 2.0).min(BADGE_MAX);
            let text = ellipsize(&label, style, max);
            let w = measure(&text, style).ceil() + 2.0 * px;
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
                    text.clone()
                },
                text,
            }
        });
        Self {
            on: true,
            size,
            kind,
            target,
            badge,
            camera: aim.mode == Mode::Window,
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

/// The picker overlay's state.
pub(crate) struct PickerState {
    /// What the capsule picks; `None` closes the picker.
    want: Option<Mode>,
    aim: Option<Aim>,
    scene: Scene,
    /// Where an empty target closes onto, and grows from.
    rest: [f32; 2],
    /// The camera's top-left, following the pointer without a re-render.
    camera: Live<[f32; 2]>,
    /// The badge last shown, kept while it fades, and how much it shows.
    /// Its fade is presentation-only, so it still fades in while a drag's
    /// instant commits move it.
    badge: Badge,
    badge_alpha: Live<f32>,
    /// Enter, active, pick-handoff, and exit lifecycle.
    lifecycle: Lifecycle,
    /// When it last looked for the pointer on another display.
    looked: f64,
    now: f64,
    /// Window lists asked for; a reply to an older one is dropped.
    loads: u64,
    /// What the capture shortcut records, for the capsule.
    shortcut: Arc<Mutex<Option<CaptureTarget>>>,
    act: Option<super::Act>,
    overlay: Option<OverlayHandle<PickerState>>,
    /// Draws a plain desktop with its windows under the picker (stills and
    /// clips).
    backdrop: bool,
    /// The whole display's badge.
    screen_label: &'static str,
    /// Labs › Unified capture bar state; `None` draws the classic picker.
    pub(super) unified: Option<unified::Bar>,
    /// Where that bar rests on its display.
    pub(super) bar_place: bar_place::BarPlace,
    /// Window under the pointer for Shift-to-Annotate when unified is active.
    pub(super) annotate: Arc<Mutex<unified::AnnotateAim>>,
}

impl PickerState {
    fn new() -> Self {
        Self {
            want: None,
            aim: None,
            scene: Scene::default(),
            rest: [720.0, 450.0],
            camera: Live::new([0.0, 0.0]),
            badge: Badge::empty([720.0, 450.0]),
            badge_alpha: Live::new(0.0),
            lifecycle: Lifecycle::Closed,
            looked: f64::NEG_INFINITY,
            now: 0.0,
            loads: 0,
            shortcut: Arc::default(),
            act: None,
            overlay: None,
            backdrop: false,
            screen_label: FULL_SCREEN,
            unified: None,
            bar_place: bar_place::BarPlace::default(),
            annotate: Arc::default(),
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

    /// Moves the scene to the aim. True when it changed.
    fn restage(&mut self) -> bool {
        let Some(aim) = &self.aim else {
            return false;
        };
        *self.shortcut.lock().unwrap_or_else(|e| e.into_inner()) = aim.shortcut();
        if self.unified.as_ref().is_some_and(|b| !b.over) && aim.windows.is_some() {
            *self.annotate.lock().unwrap_or_else(|e| e.into_inner()) = match aim.hovered() {
                Some(w) => unified::AnnotateAim::Window(w.id),
                None => unified::AnnotateAim::Desktop,
            };
        }
        let look = self.look();
        let mut scene = Scene::labelled(aim, self.rest, self.screen_label, look);
        if scene.kind == Kind::None && self.scene.kind != Kind::None {
            // The target closes onto the pointer, and grows from it next.
            self.rest = aim.pointer.unwrap_or(self.rest);
            scene = Scene::labelled(aim, self.rest, self.screen_label, look);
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
        if scene == self.scene {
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
        aim.pointer = Some(clamp_point(at, aim.size()));
        if self.restage() {
            // A new window springs to it; a drag follows the pointer.
            if self.aim.as_ref().is_some_and(|aim| aim.drag.is_some()) {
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
        let Some(aim) = &mut self.aim else {
            return;
        };
        let at = clamp_point(at, aim.size());
        aim.pointer = Some(at);
        match (aim.mode, phase) {
            (Mode::Area, Phase::Down) => {
                aim.drag = Some(at);
                self.rest = at;
                self.set_unified_drag(true);
                // The target lands at the press, closed, and opens with
                // the drag.
                tx.instant();
                self.restage();
            }
            (Mode::Area, Phase::Move) => {
                tx.instant();
                self.restage();
            }
            (Mode::Area, Phase::Up) => {
                let target = (!cancelled).then(|| aim.target()).flatten();
                match target {
                    Some(target) => self.pick(target, tx),
                    None => {
                        // Too small to record: it closes onto the release.
                        aim.drag = None;
                        self.set_unified_drag(false);
                        tx.animated();
                        self.restage();
                    }
                }
            }
            (_, Phase::Down) => {
                if let Some(target) = aim.target() {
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

    fn picked(&mut self) {
        *self.shortcut.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.annotate.lock().unwrap_or_else(|e| e.into_inner()) = unified::AnnotateAim::Unresolved;
        self.set_unified_drag(false);
        self.lifecycle = Lifecycle::PickedHold {
            at: self.now,
            hold: 2,
        };
        if let Some(overlay) = &self.overlay {
            overlay.set_input(OverlayInput::None);
        }
    }

    /// Opens on the display under the pointer, or moves there: the hidden
    /// pose lands on it now and fades in next poll. True when it moved, so
    /// the poll commits that pose.
    fn place(&mut self, mode: Mode, tx: &mut Tx) -> bool {
        pointer_display().is_some_and(|(id, display, pointer)| {
            self.place_on_display(Some(id), mode, display, pointer, tx)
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
        self.place_on_display(None, mode, display, pointer, tx)
    }

    fn place_on_display(
        &mut self,
        display_id: Option<u32>,
        mode: Mode,
        display: [f32; 4],
        pointer: [f32; 2],
        tx: &mut Tx,
    ) -> bool {
        let fresh = self.aim.as_ref().is_none_or(|aim| aim.display != display);
        if !fresh {
            return false;
        }
        let windows = self.aim.take().and_then(|aim| aim.windows);
        let pointer = [pointer[0] - display[0], pointer[1] - display[1]];
        self.rest = pointer;
        self.badge = Badge::empty(pointer);
        self.camera.set(self.pointer_offset(pointer));
        self.aim = Some(Aim {
            mode,
            display,
            windows,
            pointer: Some(pointer),
            drag: None,
        });
        if (mode == Mode::Window || self.unified.is_some())
            && self.aim.as_ref().is_some_and(|a| a.windows.is_none())
        {
            self.load_windows();
        }
        if let Some(overlay) = &self.overlay {
            overlay.set_placement(Some(placement(display)));
            overlay.resize((display[2], display[3]));
        }
        // On another display it starts over: hidden there now, fading in
        // next poll.
        self.set_unified_drag(false);
        self.reset_unified_over();
        self.place_bar(display_id, display);
        self.scene.on = false;
        self.restage();
        self.lifecycle = Lifecycle::Opening;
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
        let spawned = std::thread::Builder::new()
            .name("capture-picker-windows".into())
            .spawn(move || {
                let windows: Vec<Window> = scrawl_capture::capture::list_selectable_windows()
                    .iter()
                    .filter_map(Window::from_target)
                    .collect();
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
        if want == have {
            return false;
        }
        self.set_unified_drag(false);
        match want {
            Some(Mode::Iphone) | None => {
                if let Some(overlay) = &self.overlay {
                    overlay.set_input(OverlayInput::None);
                }
                *self.shortcut.lock().unwrap_or_else(|e| e.into_inner()) = None;
                *self.annotate.lock().unwrap_or_else(|e| e.into_inner()) =
                    unified::AnnotateAim::Unresolved;
                self.reset_unified_over();
                self.bar_act(unified::BarAction::Dock(None));
                self.bar_place = bar_place::BarPlace::default();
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
                self.aim = self.aim.take().filter(|_| self.overlay.is_none());
                true
            }
            Some(mode) => {
                if let Some(overlay) = &self.overlay {
                    overlay.set_input(OverlayInput::All);
                }
                let needs_open = have.is_none()
                    || matches!(
                        self.lifecycle,
                        Lifecycle::PickedFade { .. } | Lifecycle::PickedHidden { .. }
                    );
                if needs_open && self.overlay.is_some() {
                    self.aim = None;
                    self.place(mode, tx);
                    return true;
                }
                let was = self.aim.as_ref().map(|aim| aim.mode);
                if (mode == Mode::Window && was != Some(Mode::Window))
                    || (self.unified.is_some()
                        && self.aim.as_ref().is_some_and(|a| a.windows.is_none()))
                {
                    if mode == Mode::Window
                        && was != Some(Mode::Window)
                        && let Some(aim) = &mut self.aim
                    {
                        aim.windows = None;
                    }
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
                        self.scene.on = false;
                        self.restage();
                        self.lifecycle = Lifecycle::Opening;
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
                self.restage();
                tx.animated();
                true
            }
        }
    }
}

/// The global frame of the display under the pointer, and the pointer, in
/// the overlay's points.
fn pointer_display() -> Option<(u32, [f32; 4], [f32; 2])> {
    use scrawl_capture::screens;
    let pointer = screens::pointer()?;
    let displays = screens::displays();
    let display = &displays[screens::index_at(&displays, pointer)?];
    let scale = crate::capture_host::pixels_per_point();
    Some((
        display.id,
        display.frame.map(|v| (v / scale) as f32),
        pointer.map(|v| (v / scale) as f32),
    ))
}

/// `target`, picked in the overlay's points, in the engine's units.
fn in_engine_units(target: CaptureTarget) -> CaptureTarget {
    let scale = crate::capture_host::pixels_per_point();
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
                if let Some(overlay) = &s.overlay {
                    overlay.set_input(OverlayInput::All);
                }
                changed = true;
            } else {
                tx.wake_after(Duration::from_secs_f64((at + RETRY_AFTER_S - now).max(0.0)));
            }
        }
        _ => {}
    }
    // It follows the pointer to another display, between drags.
    if s.overlay.is_some()
        && s.lifecycle == Lifecycle::Open
        && let Some(aim) = &s.aim
        && aim.drag.is_none()
    {
        let mode = aim.mode;
        if !s.unified_menu_open() && now - s.looked >= DISPLAY_EVERY.as_secs_f64() {
            s.looked = now;
            changed |= s.place(mode, tx);
            // The bar steps below a capsule that came up in its place.
            if s.dock_bar() {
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
    if was_shown != shown
        && let Some(overlay) = &s.overlay
    {
        if shown {
            overlay.show();
        } else {
            overlay.hide();
            if s.want.is_none() || s.want == Some(Mode::Iphone) {
                s.aim = None;
            }
        }
    }
    changed
}

/// Where the picker covers `display`, a global frame (top-left origin, as
/// Scrawl's screens give it). Rune reads a rect from its display's
/// top-left, so the overlay targets the primary display (whose top-left is
/// the global origin), never the one under the pointer, which would add
/// that display's origin a second time.
pub(super) const DISPLAY: rune::DisplayTarget = rune::DisplayTarget::Primary;

pub(super) fn placement(display: [f32; 4]) -> rune::OverlayPlacement {
    rune::OverlayPlacement::Rect {
        x: display[0],
        y: display[1],
        width: display[2],
        height: display[3],
    }
}

/// Which picker an overlay is: its window's name, whether recordings see
/// it, whether it's made at launch, and who learns its window number.
pub(crate) struct PickerRole {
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
    shortcut: Arc<Mutex<Option<CaptureTarget>>>,
    annotate: Arc<Mutex<unified::AnnotateAim>>,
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
        use rune::{OverlayLevel, OverlayOptions, OverlayPlacement, OverlaySpec};
        let created = role.created;
        let spec = OverlaySpec::new(role.name, (1440.0, 900.0), view)
            .options(OverlayOptions {
                placement: Some(OverlayPlacement::FullScreen),
                display: DISPLAY,
                // Under the capsule, so its chips still take clicks.
                level: OverlayLevel::AboveStatus,
                exclude_from_capture: role.exclude_from_capture,
                input: OverlayInput::All,
                prewarm: role.prewarm,
                ..Default::default()
            })
            .release_gpu_when_hidden()
            .poll(poll)
            .on_created(move |c| {
                if let Some(window) = c.window_number {
                    created(window);
                }
            });
        let mut state = PickerState::new();
        state.screen_label = role.screen_label;
        let act: super::Act = Arc::new(act);
        state.act = Some(act.clone());
        let shortcut = state.shortcut.clone();
        let annotate = state.annotate.clone();
        let overlay = app.overlay(spec, state);
        let handle = overlay.clone();
        overlay.update(move |s, _| s.overlay = Some(handle));
        #[cfg(not(target_os = "linux"))]
        drop(act);
        Self {
            overlay,
            shortcut,
            annotate,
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
        self.set_if(mode, || true);
    }

    /// Check request ownership when the queued update reaches the UI too.
    pub(crate) fn set_if(
        &self,
        mode: Option<Mode>,
        current: impl FnOnce() -> bool + Send + 'static,
    ) {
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
            if !current() {
                return;
            }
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
        let target = *self.shortcut.lock().unwrap_or_else(|e| e.into_inner());
        if target.is_some() {
            self.overlay.update(|s, tx| {
                s.picked();
                tx.wake_after(Duration::ZERO);
            });
        }
        target
    }
}

// ─── View ────────────────────────────────────────────────────────────────────

pub(crate) fn view(s: &PickerState, cx: &mut Cx<PickerState>) -> El {
    let p = Paint::new(cx.system_dark(), cx.env().scale);
    let k = p.k;
    let scene = &s.scene;
    let [w, h] = scene.size;
    let mode = s.aim.as_ref().map(|aim| aim.mode);
    let cursor = match &s.unified {
        Some(bar) => {
            if bar.over {
                Cursor::Default
            } else {
                Cursor::Hidden
            }
        }
        None => match mode {
            Some(Mode::Area) => Cursor::Crosshair,
            Some(Mode::Window) => Cursor::Hidden,
            _ => Cursor::Pointer,
        },
    };
    let mut root = el()
        .key("picker")
        .size(w, h)
        .cursor(cursor)
        .hover_motion_within(rune::Anim::INSTANT, rune::Anim::INSTANT)
        .on_pointer_move_local(|s: &mut PickerState, e, tx| s.moved([e.x, e.y], tx))
        .on_drag(|s: &mut PickerState, d, tx| {
            s.dragged(d.phase, [d.x, d.y], d.cancelled(), tx);
        });
    if s.backdrop {
        root = root.child(desktop(p, s));
    }
    let reduced = cx.is_reduced_motion();
    let look = s.look();
    let layer = el()
        .key("layer")
        .trace_name("picker")
        .absolute(0.0, 0.0)
        .size(w, h)
        .opacity(if scene.on { 1.0 } else { 0.0 })
        .opacity_motion(FADE)
        .motion(if s.unified.is_some() {
            unified::MOVE
        } else {
            MOVE
        })
        .child(dim(p, scene.kind, scene.target, true, look));
    if let Some(bar) = &s.unified {
        let gp = super::glass::paint(cx.system_dark(), cx.env().scale);
        return unified::finish_view(root, layer, p, gp, s, bar, reduced);
    }
    let badge = &s.badge;
    let [bx, by, bw, bh] = badge.rect;
    let swap = Transition::blur(if reduced { 0.0 } else { super::PRESENCE_BLUR })
        .combined(Transition::scale(if reduced { 1.0 } else { 0.96 }))
        .springs(rune::SpringPair::new(
            FADE,
            super::tuning::get().content_out,
        ));
    let mut pill = row()
        .key("badge")
        .trace_name("badge")
        .absolute(bx, by)
        .size(bw, bh)
        .radius(bh * 0.5)
        .fill(k.c.bg_base)
        .border(p.hair, k.c.border_base)
        .live_opacity(s.badge_alpha.smooth(FADE));
    for shadow in &k.elevation.floating {
        pill = pill.box_shadow(*shadow);
    }
    root = root.child(
        layer.child(
            pill.child(
                el().key("badge-clip")
                    .absolute(0.0, 0.0)
                    .size(bw, bh)
                    .clip_rounded(bh * 0.5)
                    .child(
                        el().key(format!("text:{}", badge.key))
                            .absolute(BADGE_PX, 0.0)
                            .size(bw - 2.0 * BADGE_PX, bh)
                            .child(
                                row()
                                    .center()
                                    .size(bw - 2.0 * BADGE_PX, bh)
                                    .child(text(&badge.text).font(BADGE_TEXT).color(p.text())),
                            )
                            .transition(swap),
                    ),
            ),
        ),
    );
    // Beside the layer rather than in it, as the pointer it stands in for.
    if scene.camera {
        root = root.child(
            camera(p)
                .live_offset(&s.camera)
                .opacity(if scene.on { 1.0 } else { 0.0 })
                .opacity_motion(FADE),
        );
    }
    root
}

/// The dim around `target` (`[x, y, w, h]` in the overlay's points) and
/// the outline `kind` gives it: one border reaching past every edge of the
/// display, so it moves with the target in one piece. A window is tinted
/// only while `tinted`, as the picker aims; the recording dim
/// ([`super::recording_dim`]) draws the same hole and outline untinted.
pub(super) fn dim(
    p: Paint,
    kind: Kind,
    [x, y, tw, th]: [f32; 4],
    tinted: bool,
    look: unified::Look,
) -> El {
    if look == unified::Look::Unified {
        return unified::dim(p, kind, [x, y, tw, th], tinted);
    }
    let k = p.k;
    let (radius, ring, ring_color, edge_color, tint) = match kind {
        Kind::Window => (
            WINDOW_RADIUS,
            WINDOW_RING,
            k.alpha(k.c.border_focus, 0.93),
            k.alpha(k.c.black, 0.0),
            k.alpha(k.c.border_focus, if tinted { TINT } else { 0.0 }),
        ),
        Kind::Area | Kind::Screen => (
            0.0,
            AREA_RING,
            k.alpha(k.c.white, 0.92),
            k.alpha(k.c.black, AREA_EDGE),
            k.alpha(k.c.white, 0.0),
        ),
        Kind::None => (
            0.0,
            AREA_RING,
            k.alpha(k.c.white, 0.0),
            k.alpha(k.c.black, 0.0),
            k.alpha(k.c.white, 0.0),
        ),
    };
    el().key("dim")
        .trace_name("dim")
        .absolute(x - REACH, y - REACH)
        .size(tw + 2.0 * REACH, th + 2.0 * REACH)
        .radius(radius + REACH)
        .border(REACH, k.alpha(k.c.black, DIM))
        .child(
            el().key("target")
                .trace_name("target")
                .absolute(REACH, REACH)
                .size(tw, th)
                .radius(radius)
                .fill(tint)
                .child(
                    el().trace_name("edge")
                        .absolute(-AREA_RING, -AREA_RING)
                        .size(tw + 2.0 * AREA_RING, th + 2.0 * AREA_RING)
                        .radius(radius + AREA_RING)
                        .border(AREA_RING, edge_color)
                        .child(
                            el().trace_name("ring")
                                .absolute(AREA_RING, AREA_RING)
                                .size(tw, th)
                                .radius(radius)
                                .border(ring, ring_color),
                        ),
                ),
        )
}

/// Scrawl's camera cursor: a dark disc with a camera on it.
fn camera(p: Paint) -> El {
    let k = p.k;
    let mut disc = el()
        .key("camera")
        .trace_name("camera")
        .absolute(0.0, 0.0)
        .size(CAMERA, CAMERA)
        .radius(CAMERA * 0.5)
        .fill(k.c.bg_base)
        .border(p.hair, k.c.border_base);
    for shadow in &k.elevation.floating {
        disc = disc.box_shadow(*shadow);
    }
    let ink = p.text();
    disc.child(
        el().absolute(15.5, 10.5)
            .size(9.0, 2.5)
            .corners([1.5, 1.5, 0.0, 0.0])
            .fill(ink),
    )
    .child(
        el().trace_name("camera-body")
            .absolute(9.5, 13.0)
            .size(21.0, 14.5)
            .radius(3.5)
            .fill(ink)
            .child(
                el().absolute(6.0, 2.75)
                    .size(9.0, 9.0)
                    .radius(4.5)
                    .fill(k.c.bg_base)
                    .child(
                        el().absolute(2.25, 2.25)
                            .size(4.5, 4.5)
                            .radius(2.25)
                            .fill(ink),
                    ),
            ),
    )
}

/// A plain desktop with the aim's windows on it, back to front.
fn desktop(p: Paint, s: &PickerState) -> El {
    let Some(aim) = &s.aim else {
        return el()
            .size(s.scene.size[0], s.scene.size[1])
            .fill(p.k.c.layer_03);
    };
    desk(p, aim.display, aim.windows.as_deref().unwrap_or_default())
}

/// A plain desktop for stills: `display` (global points) with `windows`,
/// front first.
pub(super) fn desk(p: Paint, display: [f32; 4], windows: &[Window]) -> El {
    let k = p.k;
    let mut desk = el().size(display[2], display[3]).fill(k.c.layer_03);
    for window in windows.iter().rev() {
        let [x, y, ww, wh] = window.frame;
        let mut pane = el()
            .absolute(x - display[0], y - display[1])
            .size(ww, wh)
            .radius(WINDOW_RADIUS)
            .fill(k.c.bg_base)
            .border(p.hair, k.c.border_base);
        for shadow in &k.elevation.floating {
            pane = pane.box_shadow(*shadow);
        }
        desk = desk.child(
            pane.child(
                el().absolute(0.0, 0.0)
                    .size(ww, 28.0)
                    .corners([WINDOW_RADIUS, WINDOW_RADIUS, 0.0, 0.0])
                    .fill(k.c.layer_01),
            )
            .child(
                el().absolute(16.0, 44.0)
                    .size((ww - 32.0).max(0.0) * 0.6, 10.0)
                    .radius(5.0)
                    .fill(k.c.layer_02),
            )
            .child(
                el().absolute(16.0, 64.0)
                    .size((ww - 32.0).max(0.0) * 0.4, 10.0)
                    .radius(5.0)
                    .fill(k.c.layer_02),
            ),
        );
    }
    desk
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
            },
            Window {
                id: 2,
                frame: [420.0, 240.0, 460.0, 300.0],
                label: "Zed — hex".into(),
            },
        ]
    }

    pub(crate) fn aim(mode: Mode, pointer: [f32; 2]) -> Aim {
        Aim {
            mode,
            display: [0.0, 0.0, 960.0, 600.0],
            windows: Some(windows()),
            pointer: Some(pointer),
            drag: None,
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
    fn an_area_is_kept_on_the_display_and_needs_a_minimum_side() {
        let size = [960.0, 600.0];
        assert_eq!(
            area_rect([100.0, 100.0], [40.0, 400.0], size),
            Some([40.0, 100.0, 60.0, 300.0])
        );
        assert_eq!(
            area_rect([900.0, 500.0], [1200.0, 700.0], size),
            Some([900.0, 500.0, 60.0, 100.0])
        );
        assert_eq!(area_rect([100.0, 100.0], [130.0, 400.0], size), None);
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
        let on = aim(Mode::Window, [500.0, 300.0]);
        assert_eq!(on.target(), Some(CaptureTarget::Window { id: 1 }));
        let off = Aim {
            display: [1440.0, -200.0, 960.0, 600.0],
            pointer: Some([20.0, 30.0]),
            windows: Some(Vec::new()),
            ..aim(Mode::Window, [0.0, 0.0])
        };
        assert_eq!(
            off.target(),
            Some(CaptureTarget::Display {
                at: [1460.0, -170.0]
            })
        );
        let loading = Aim {
            windows: None,
            ..on
        };
        assert_eq!(loading.target(), None);
    }

    #[test]
    fn an_area_records_once_dragged_and_the_shortcut_records_the_display_before() {
        let mut area = aim(Mode::Area, [300.0, 200.0]);
        assert_eq!(area.target(), None);
        assert_eq!(
            area.shortcut(),
            Some(CaptureTarget::Display { at: [300.0, 200.0] })
        );
        area.drag = Some([100.0, 120.0]);
        assert_eq!(
            area.target(),
            Some(CaptureTarget::Area {
                rect: [100.0, 120.0, 200.0, 80.0]
            })
        );
        assert_eq!(area.shortcut(), area.target());
    }

    #[test]
    fn the_scene_shows_the_window_the_screen_or_the_drag() {
        let rest = [0.0, 0.0];
        let window = Scene::at(&aim(Mode::Window, [500.0, 300.0]), rest);
        assert_eq!(
            (window.kind, window.target),
            (Kind::Window, [120.0, 90.0, 520.0, 340.0])
        );
        assert!(window.camera);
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
        assert!(!drag.camera);
    }

    #[test]
    fn a_window_off_the_display_edge_is_clipped_to_it() {
        let mut aim = aim(Mode::Window, [100.0, 100.0]);
        aim.windows = Some(vec![Window {
            id: 3,
            frame: [-200.0, 50.0, 400.0, 300.0],
            label: "Notes".into(),
        }]);
        let scene = Scene::at(&aim, [0.0, 0.0]);
        assert_eq!(scene.target, [0.0, 50.0, 200.0, 300.0]);
    }
}
