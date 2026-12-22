//! Labs › Unified capture (macOS): the finer crosshair, lighter veil with
//! corner ticks, compact readout, and the selection toolbar,
//! drawn inside the picker overlay.

use std::time::Duration;

use rune::{El, Shadow, Spring, TextStyle, el};

use super::super::{flow::Mode, surface};
use super::reticle::{POINTER_DISC, RETICLE, ocr_tag, reticle, window_pointer};
use super::unified_bar::bar;
use super::{
    AREA_RING, BADGE_H, BADGE_PX, DimStyle, FADE, Kind, POINTER_GAP, PickerState, WINDOW_RADIUS,
};
use crate::app_settings::{MaxResolution, RecordingCodec, RecordingQuality, ScreenshotSettings};
use crate::desktop::i18n::tr;
use crate::desktop::overlay_dock::Claim;
use crate::rune_ui::controls::Paint;

/// Classic picker look vs Labs › Unified capture look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Classic,
    Unified,
}

/// Cached window resolution under the pointer for Shift-to-Annotate.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AnnotateAim {
    /// Windows have not loaded yet, or the pointer has only been seen over the
    /// capture bar since opening or crossing displays.
    #[default]
    Unresolved,
    /// Windows loaded and the pointer is over empty desktop.
    Desktop,
    /// Windows loaded and `id` is the front-most window under the pointer.
    Window(u32),
}

/// Whether the picker / unified bar is aiming a screenshot, a recording, or
/// (developer builds) a read of its text.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    Shot,
    Record,
    /// Read the text in a still area or the whole screen instead of saving the
    /// picture: macOS developer builds only, offered between Record and Annotate.
    Text,
}

/// Whether the bar offers [`Purpose::Text`]: developer builds only, as the
/// Text shortcut is. The bar is macOS's, so a stable build keeps its Screenshot
/// and Record bar exactly as it was.
pub(crate) fn text_enabled() -> bool {
    crate::dev_build::is_dev_build()
}

/// A choice or lifecycle signal emitted by the unified capture bar.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BarAction {
    Purpose(Purpose),
    Target(Mode),
    Annotate,
    Close,
    Microphone(String),
    SystemAudio(bool),
    /// The bar's timer toggle changed; `true` when armed for this session.
    Timer(bool),
    /// One of the bar's Options, chosen.
    Option(RecordOption),
    /// The bar's Options opened or closed, so Escape closes them before the picker.
    OptionsOpen(bool),
    Dragging(bool),
    MenuOpen(bool),
    /// The bar's claim in the overlay dock; `None` once the picker closes.
    Dock(Option<Claim>),
}

/// How a recording is made, as the bar's Options show it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RecordOptions {
    /// One pixel a point rather than a Retina display's two.
    pub one_x: bool,
    pub max_resolution: MaxResolution,
    pub fps: u32,
    pub codec: RecordingCodec,
    pub quality: RecordingQuality,
}

/// One of [`RecordOptions`], chosen on the bar.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecordOption {
    OneX(bool),
    MaxResolution(MaxResolution),
    Fps(u32),
    Codec(RecordingCodec),
    Quality(RecordingQuality),
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl RecordOptions {
    pub(crate) fn of(settings: &ScreenshotSettings) -> Self {
        Self {
            one_x: settings.scale_to_1x,
            max_resolution: settings.max_resolution,
            fps: settings.fps(),
            codec: settings.record_codec,
            quality: settings.quality,
        }
    }

    pub(crate) fn set(&mut self, option: RecordOption) {
        match option {
            RecordOption::OneX(on) => self.one_x = on,
            RecordOption::MaxResolution(size) => self.max_resolution = size,
            RecordOption::Fps(fps) => self.fps = fps,
            RecordOption::Codec(codec) => self.codec = codec,
            RecordOption::Quality(quality) => self.quality = quality,
        }
    }

    /// What the recording gives up against every Retina pixel at 60 fps and High, in the
    /// order the Options list them ("1× · 1080p · 30 fps · Medium"); `None` when nothing.
    /// The bar shows it, so a smaller or choppier recording is never a surprise. Either
    /// codec keeps the whole picture, so it isn't one of them.
    pub(crate) fn reduced(self) -> Option<String> {
        let parts = [
            self.one_x.then_some("1×"),
            (self.max_resolution != MaxResolution::Original)
                .then(|| tr(self.max_resolution.name())),
            (self.fps < 60).then(|| tr("30 fps")),
            (self.quality != RecordingQuality::High).then(|| tr(self.quality.name())),
        ];
        let parts: Vec<&str> = parts.into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl RecordOption {
    /// Makes the choice in `settings`.
    pub(crate) fn remember(self, settings: &mut ScreenshotSettings) {
        match self {
            Self::OneX(on) => settings.scale_to_1x = on,
            Self::MaxResolution(size) => settings.max_resolution = size,
            Self::Fps(fps) => settings.frame_rate = fps,
            Self::Codec(codec) => settings.record_codec = codec,
            Self::Quality(quality) => settings.quality = quality,
        }
    }
}

/// Snapshot the session's choices once, before moving settings into the bar.
#[derive(Clone, Copy)]
pub(crate) struct Controls {
    pub stills: bool,
    pub recording: bool,
    pub cursor_info: bool,
    pub position: crate::app_settings::ScreenshotToolbar,
}

#[cfg(target_os = "macos")]
impl Controls {
    pub(crate) fn of(settings: &ScreenshotSettings) -> Self {
        Self {
            stills: crate::labs::screenshots(),
            recording: crate::app_settings::screen_recording_on()
                && crate::capture_host::snapshot().recording.is_none(),
            cursor_info: settings.cursor_info,
            position: settings.toolbar_position,
        }
    }
}

/// The unified capture bar's state inside [`PickerState`].
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone)]
pub(crate) struct Bar {
    pub purpose: Purpose,
    pub controls: Controls,
    /// Whether this session shows the toolbar. Direct capture shortcuts keep
    /// it hidden without changing the saved position preference.
    pub show_toolbar: bool,
    pub annotate: bool,
    pub microphone: String,
    pub microphones: Option<Vec<String>>,
    pub load_microphones: fn() -> Vec<String>,
    pub system_audio: bool,
    pub options: RecordOptions,
    /// Whether the Options are open. They show only while it records
    /// ([`PickerState::options_open`]).
    pub options_open: bool,
    pub over: bool,
    pub act: fn(BarAction),
    /// The configured delay in seconds for the bar's opt-in timer. Zero hides
    /// the timer control; presets are 2, 3, 5, or 10.
    pub timer_seconds: u32,
    /// Whether this session's timer is armed. Session-local, starts false, and
    /// stays as set while the bar switches purpose.
    pub timer_armed: bool,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Bar {
    /// The controller closes a session when both capture modes are unavailable.
    pub(super) fn shown_purpose(&self) -> Purpose {
        match self.purpose {
            Purpose::Record if self.controls.recording => Purpose::Record,
            Purpose::Text if self.controls.stills && text_enabled() => Purpose::Text,
            _ if !self.controls.stills && self.controls.recording => Purpose::Record,
            _ => Purpose::Shot,
        }
    }

    pub(super) fn cursor_purpose(&self) -> Option<Purpose> {
        let purpose = self.shown_purpose();
        (self.controls.cursor_info || purpose == Purpose::Text).then_some(purpose)
    }

    pub(super) fn has_toolbar(&self) -> bool {
        self.show_toolbar
            && self.controls.position != crate::app_settings::ScreenshotToolbar::None
            && (self.controls.stills || self.controls.recording)
    }
}

pub(super) const MOVE: Spring = Spring::new(0.065, 0.0);
const VEIL_AREA: f32 = 0.24;
const VEIL_WINDOW: f32 = 0.07;
const VEIL_MIN: f32 = 4.0;
const TICK: f32 = 6.0;
pub(super) const TICK_MIN_SIDE: f32 = 24.0;
const AREA_RING_ALPHA: f32 = 0.98;
const AREA_EDGE_ALPHA: f32 = 0.52;
const AREA_SHADOW_OFFSET_Y: f32 = 1.0;
const AREA_SHADOW_BLUR: f32 = 4.0;
const AREA_SHADOW_ALPHA: f32 = 0.35;
const WINDOW_RING: f32 = 1.0;
const SCREEN_RING: f32 = 1.5;
pub(super) const READOUT_H: f32 = 18.0;
pub(super) const READOUT_PX: f32 = 6.0;
pub(super) const READOUT_GAP: f32 = 12.0;

impl PickerState {
    /// Configure and place unified capture in the same update, without an
    /// aim-less staging frame. Classic keeps its hidden-pose/fade sequence.
    pub(super) fn open_session(
        &mut self,
        id: u64,
        mode: Mode,
        screen_label: &'static str,
        bar: Option<Bar>,
        frozen: Vec<super::FrozenDisplay>,
        tx: &mut rune::Tx,
    ) {
        self.session_id = id;
        self.menu_open = false;
        self.frozen = frozen;
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .annotate = AnnotateAim::Unresolved;
        self.screen_label = screen_label;
        let mut bar = bar;
        if let Some(bar) = &mut bar {
            bar.timer_armed = false;
            bar.options_open = false;
            bar.over = false;
        }
        self.unified = bar;
        self.want = Some(mode);
        // Poll includes placement AND the overlay's show transition. Calling
        // follow alone would lose that transition on the next poll. Only
        // unified opens opaque: keep classic's existing hidden-pose poll so
        // the host's poll cannot advance its fade in this same update/frame.
        if self.unified.is_some() {
            super::poll(self, self.now, tx);
        } else {
            self.restage();
        }
        tx.wake_after(Duration::ZERO);
    }

    pub(super) fn look(&self) -> Look {
        if self.unified.is_some() {
            Look::Unified
        } else {
            Look::Classic
        }
    }

    pub(super) fn bar_visible(&self) -> bool {
        self.unified.as_ref().is_some_and(Bar::has_toolbar)
            && self.scene.on
            && !self.lifecycle.is_picked()
            && self.aim.as_ref().is_none_or(|aim| aim.drag.is_none())
    }

    pub(super) fn pointer_offset(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let half = if self.unified.is_some() {
            if self.aim.as_ref().is_some_and(|aim| aim.mode == Mode::Area) {
                RETICLE * 0.5
            } else {
                POINTER_DISC * 0.5
            }
        } else {
            super::CAMERA * 0.5
        };
        [x - half, y - half]
    }

    pub(super) fn bar_act(&self, action: BarAction) {
        if let Some(bar) = &self.unified {
            (bar.act)(action);
        }
    }

    pub(super) fn set_unified_drag(&self, dragging: bool) {
        self.bar_act(BarAction::Dragging(dragging));
    }

    pub(super) fn set_unified_menu(&mut self, open: bool) {
        if self.menu_open != open {
            self.menu_open = open;
            self.bar_act(BarAction::MenuOpen(open));
        }
    }

    pub(super) fn reset_unified_over(&mut self) {
        if let Some(bar) = &mut self.unified {
            bar.over = false;
        }
        self.set_unified_menu(false);
        self.set_options_open(false);
    }

    /// Whether the bar's Options show: opened, on a bar that's up and aiming a recording.
    pub(super) fn options_open(&self) -> bool {
        self.bar_visible()
            && self
                .unified
                .as_ref()
                .is_some_and(|bar| bar.options_open && bar.shown_purpose() == Purpose::Record)
    }

    /// Opens or closes the bar's Options, and tells the controller.
    pub(super) fn set_options_open(&mut self, open: bool) {
        if let Some(bar) = &mut self.unified
            && bar.options_open != open
        {
            bar.options_open = open;
            (bar.act)(BarAction::OptionsOpen(open));
        }
    }

    /// Closes Options a bar no longer aiming a recording can't show.
    pub(super) fn close_options_off_record(&mut self) {
        if self
            .unified
            .as_ref()
            .is_some_and(|bar| bar.shown_purpose() != Purpose::Record)
        {
            self.set_options_open(false);
        }
    }

    pub(super) fn unified_menu_open(&self) -> bool {
        self.menu_open
    }
}

impl super::PickerOverlay {
    /// Atomically transitions and stages session `id` on the main thread when
    /// `prepare` returns `Some((mode, screen_label, purpose, bar))`.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn open_session_with(
        &self,
        id: u64,
        opened: std::time::Instant,
        fast_path: bool,
        frozen: Vec<super::FrozenDisplay>,
        prepare: impl FnOnce() -> Option<(Mode, &'static str, Purpose, Option<Bar>)> + Send + 'static,
    ) {
        self.overlay.update(move |s, tx| {
            let Some((mode, screen_label, purpose, bar)) = prepare() else {
                return;
            };
            s.classic_purpose = purpose;
            s.open_session(id, mode, screen_label, bar, frozen, tx);
            tracing::info!(target: "hex::screenshots",
                open_ms = opened.elapsed().as_secs_f64() * 1000.0,
                fast_path, placed = s.aim.is_some(), "screenshot picker staged");
        });
    }

    /// Closes session `id` if it is still the staged session on the main thread
    /// (so a late close from a superseded session never hides a newer one).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn close_session(&self, id: u64) {
        self.overlay.update(move |s, tx| {
            if s.session_id != id {
                return;
            }
            s.want = None;
            // Commit the close even if another open is queued in this poll.
            // Otherwise the next session can inherit the old aim and drag.
            s.follow(tx);
            tx.wake_after(Duration::ZERO);
        });
    }

    /// Switches target `mode` for session `id` if `current()` still holds.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn set_session_mode_if(
        &self,
        id: u64,
        mode: Mode,
        current: impl FnOnce() -> bool + Send + 'static,
    ) {
        self.overlay.update(move |s, tx| {
            if s.session_id != id || !current() {
                return;
            }
            s.want = Some(mode);
            tx.wake_after(Duration::ZERO);
        });
    }

    /// Mutates the active unified bar for session `id` if `current()` still holds.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn update_bar_if(
        &self,
        id: u64,
        current: impl FnOnce() -> bool + Send + 'static,
        f: impl FnOnce(&mut Bar) + Send + 'static,
    ) {
        self.overlay.update(move |s, tx| {
            if s.session_id != id || !current() {
                return;
            }
            if let Some(bar) = &mut s.unified {
                f(bar);
                s.close_options_off_record();
                s.restage();
                s.dock_bar();
                tx.instant();
            }
        });
    }

    /// Closes the bar's Options, as Escape does while they're open.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn close_options(&self) {
        self.overlay.update(|s, tx| {
            s.set_options_open(false);
            tx.animated();
        });
    }

    /// The bar aims a screenshot or a recording now, as a click on that
    /// segment does (⌘⇧4, ⌘⇧5 and Tab while it's open), if `current()` still
    /// holds on the main thread. Its segment moves over rather than jumps.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn set_bar_purpose_if(
        &self,
        id: u64,
        purpose: Purpose,
        current: impl FnOnce() -> bool + Send + 'static,
    ) {
        self.overlay.update(move |s, tx| {
            if s.session_id == id
                && current()
                && let Some(bar) = &mut s.unified
                && bar.purpose != purpose
            {
                bar.purpose = purpose;
                s.close_options_off_record();
                s.restage();
                if let Some(pointer) = s.aim.as_ref().and_then(|a| a.pointer) {
                    s.camera.set(s.pointer_offset(pointer));
                }
                s.dock_bar();
                tx.animated();
            }
        });
    }

    /// Sets the bar's purpose and whether this session shows the toolbar,
    /// atomically, when `current()` still holds on the main thread. A direct
    /// capture shortcut hides it here without touching saved settings; the
    /// capture-toolbar shortcut brings it back under the saved position.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn set_bar_picker_if(
        &self,
        id: u64,
        purpose: Purpose,
        show_toolbar: bool,
        current: impl FnOnce() -> bool + Send + 'static,
    ) {
        self.overlay.update(move |s, tx| {
            if s.session_id != id || !current() {
                return;
            }
            let Some(bar) = &mut s.unified else {
                return;
            };
            let purpose_changed = bar.purpose != purpose;
            let toolbar_changed = bar.show_toolbar != show_toolbar;
            if !purpose_changed && !toolbar_changed {
                return;
            }
            bar.purpose = purpose;
            bar.show_toolbar = show_toolbar;
            s.close_options_off_record();
            s.restage();
            if let Some(pointer) = s.aim.as_ref().and_then(|a| a.pointer) {
                s.camera.set(s.pointer_offset(pointer));
            }
            s.dock_bar();
            if purpose_changed {
                tx.animated();
            } else {
                tx.instant();
            }
        });
    }

    /// Snapshots the cached window resolution under the pointer without
    /// blocking on WindowServer.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn annotate_aim(&self) -> AnnotateAim {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .annotate
    }

    /// The active picker display's target (`CaptureTarget::Display { at }`),
    /// if a display is staged.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn display_target(&self) -> Option<super::PickerDisplay> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .display
    }
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn resolve_annotate_aim(
    aim: AnnotateAim,
    fallback_window: impl FnOnce() -> Option<u32>,
) -> crate::capture_host::CaptureTarget {
    match aim {
        AnnotateAim::Window(id) => crate::capture_host::CaptureTarget::Window { id },
        AnnotateAim::Desktop => crate::capture_host::CaptureTarget::Pointer,
        AnnotateAim::Unresolved => fallback_window()
            .map_or(crate::capture_host::CaptureTarget::Pointer, |id| {
                crate::capture_host::CaptureTarget::Window { id }
            }),
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn resolve_window_under_pointer() -> Option<u32> {
    let pointer = scrawl_capture::screens::pointer()?;
    let scale = crate::capture_host::pixels_per_point();
    let at = pointer.map(|v| (v / scale) as f32);
    let windows: Vec<super::Window> = scrawl_capture::capture::list_selectable_windows()
        .iter()
        .filter_map(|target| super::Window::from_target(target, scale))
        .collect();
    super::window_at(&windows, at).map(|w| w.id)
}

/// Tabular small-medium readout style for Area dimensions.
pub(super) fn readout_style() -> TextStyle {
    surface::small().features("'tnum' 1")
}

/// Measurement metrics `(style, height, px, pointer_gap)` for a unified badge.
pub(super) fn badge_metrics(kind: Kind) -> (TextStyle, f32, f32, f32) {
    match kind {
        Kind::Area => (readout_style(), READOUT_H, READOUT_PX, READOUT_GAP),
        _ => (surface::medium(), BADGE_H, BADGE_PX, POINTER_GAP),
    }
}

/// Outside veil opacity for the unified look: zero before drag and on full
/// screen, light on windows, and crisp on areas once dragged past `VEIL_MIN`.
pub(super) fn veil_alpha(kind: Kind, tw: f32, th: f32) -> f32 {
    match kind {
        Kind::None | Kind::Screen => 0.0,
        Kind::Window => VEIL_WINDOW,
        Kind::Area => {
            if tw < VEIL_MIN && th < VEIL_MIN {
                0.0
            } else {
                VEIL_AREA
            }
        }
    }
}

pub(super) fn dim_style(p: Paint, kind: Kind, tw: f32, th: f32, tinted: bool) -> DimStyle {
    let k = p.k;
    let veil = veil_alpha(kind, tw, th);
    match kind {
        Kind::None => DimStyle {
            veil,
            radius: 0.0,
            ring: 0.0,
            ring_color: k.alpha(k.c.white, 0.0),
            edge: 0.0,
            edge_radius: 0.0,
            edge_color: k.alpha(k.c.black, 0.0),
            tint: k.alpha(k.c.white, 0.0),
        },
        Kind::Area => DimStyle {
            veil,
            radius: 0.0,
            ring: AREA_RING,
            ring_color: k.alpha(k.c.white, AREA_RING_ALPHA),
            edge: AREA_RING,
            edge_radius: 0.0,
            edge_color: k.alpha(k.c.black, AREA_EDGE_ALPHA),
            tint: k.alpha(k.c.white, 0.0),
        },
        Kind::Window => DimStyle {
            veil,
            radius: WINDOW_RADIUS,
            ring: WINDOW_RING,
            ring_color: k.alpha(k.c.border_focus, 0.98),
            edge: 0.0,
            edge_radius: WINDOW_RADIUS,
            edge_color: k.alpha(k.c.black, 0.0),
            tint: k.alpha(k.c.border_focus, if tinted { 0.11 } else { 0.0 }),
        },
        Kind::Screen => DimStyle {
            veil,
            radius: 0.0,
            ring: SCREEN_RING,
            ring_color: k.c.border_focus,
            edge: 0.0,
            edge_radius: 0.0,
            edge_color: k.alpha(k.c.black, 0.0),
            tint: k.alpha(k.c.border_focus, if tinted { 0.07 } else { 0.0 }),
        },
    }
}

/// Corner tick `(stroke, outset)` in points: 1.5 pt at 2x / 1 pt at 1x, with
/// the dark twin's inner edge flush against `AREA_RING` (3 pt out at any scale).
fn tick_metrics(pad: f32) -> (f32, f32) {
    let stroke = 2.0 - pad;
    (stroke, AREA_RING + stroke + pad)
}

/// Four outside corner ticks (`TICK × TICK`) over one-pixel larger dark twins.
pub(super) fn add_ticks(mut target: El, p: Paint, tw: f32, th: f32) -> El {
    let k = p.k;
    let light = k.alpha(k.c.white, AREA_RING_ALPHA);
    let dark = k.alpha(k.c.black, AREA_EDGE_ALPHA);
    let pad = p.hair;
    let (stroke, outset) = tick_metrics(pad);
    // `border_sides` order is `[top, right, bottom, left]`.
    let corners = [
        (-outset, -outset, [true, false, false, true]),
        (tw + outset - TICK, -outset, [true, true, false, false]),
        (
            tw + outset - TICK,
            th + outset - TICK,
            [false, true, true, false],
        ),
        (-outset, th + outset - TICK, [false, false, true, true]),
    ];
    for (cx, cy, mask) in corners {
        let dark_sides = mask.map(|on| if on { stroke + 2.0 * pad } else { 0.0 });
        let light_sides = mask.map(|on| if on { stroke } else { 0.0 });
        target = target
            .child(
                el().absolute(cx - pad, cy - pad)
                    .size(TICK + 2.0 * pad, TICK + 2.0 * pad)
                    .border_sides(dark_sides, dark),
            )
            .child(
                el().absolute(cx, cy)
                    .size(TICK, TICK)
                    .border_sides(light_sides, light),
            );
    }
    target
}

/// The selected area's outer shadow behind `dim`; `shadow_outside` keeps the
/// unfilled selection cutout clear.
pub(super) fn area_shadow(p: Paint, [sx, sy, sw, sh]: [f32; 4]) -> El {
    el().key("area-shadow")
        .trace_name("area-shadow")
        .absolute(sx - AREA_RING, sy - AREA_RING)
        .size(sw + 2.0 * AREA_RING, sh + 2.0 * AREA_RING)
        .shadow_outside()
        .box_shadow(Shadow {
            x: 0.0,
            y: AREA_SHADOW_OFFSET_Y,
            blur: AREA_SHADOW_BLUR,
            spread: 0.0,
            color: p.k.alpha(p.k.c.black, AREA_SHADOW_ALPHA),
            inset: false,
        })
        .a11y_hidden()
}

/// Completes the unified picker view: badge, reticle or compact pointer, and bar.
pub(super) fn finish_view(
    root: El,
    layer: El,
    p: Paint,
    gp: Paint,
    s: &PickerState,
    bar_state: &Bar,
    reduced: bool,
) -> El {
    let mode = s.aim.as_ref().map(|aim| aim.mode);
    let area = mode == Some(Mode::Area);
    let dragging = s.aim.as_ref().is_some_and(|aim| aim.drag.is_some());
    let options = s.options_open();
    let over_bar = s.bar_visible() && (bar_state.over || s.unified_menu_open() || options);
    let purpose = bar_state.shown_purpose();
    let pointer = if area {
        reticle(p, purpose, s.reticle_flip)
            .live_offset(&s.camera)
            .opacity(if s.scene.on && !dragging && !over_bar {
                1.0
            } else {
                0.0
            })
            .opacity_motion(FADE)
    } else {
        window_pointer(p, purpose)
            .live_offset(&s.camera)
            .opacity(if s.scene.on && !over_bar { 1.0 } else { 0.0 })
            .opacity_motion(FADE)
    };
    let cursor = bar_state.cursor_purpose().is_some();
    let layer = if over_bar && cursor {
        layer
    } else {
        let badge = super::badge_pill(gp, &s.badge, &s.badge_alpha, reduced, Look::Unified);
        // Keep the readout attached to the pointer while the target springs.
        layer.child(if cursor {
            badge.motion(Spring::NONE)
        } else {
            badge
        })
    };
    let mut root = root.child(layer).child(pointer);
    if purpose == Purpose::Text {
        root = root.child(
            ocr_tag(p, area, s.reticle_flip)
                .live_offset(&s.camera)
                .opacity(if s.scene.on && !over_bar { 1.0 } else { 0.0 })
                .opacity_motion(FADE),
        );
    }
    if !bar_state.has_toolbar() {
        return root;
    }
    #[cfg(target_os = "macos")]
    if options {
        // The scrim under the bar, so the bar's own controls still work; the Options above.
        return root
            .child(super::unified_options::scrim(s))
            .child(bar(gp, s, bar_state))
            .child(super::unified_options::popover(gp, s, bar_state));
    }
    root.child(bar(gp, s, bar_state))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_selection_uses_upgraded_dual_stroke_and_veil() {
        for dark in [false, true] {
            let p = Paint::new(dark, 2.0);
            let k = p.k;
            let area = dim_style(p, Kind::Area, 200.0, 120.0, false);
            assert_eq!(area.veil, 0.24);
            assert_eq!(area.ring, 1.0);
            assert_eq!(area.ring_color, k.alpha(k.c.white, 0.98));
            assert_eq!(area.edge, 1.0);
            assert_eq!(area.edge_color, k.alpha(k.c.black, 0.52));

            let window = dim_style(p, Kind::Window, 200.0, 120.0, false);
            assert_eq!(window.veil, VEIL_WINDOW);
            assert_eq!(window.ring_color, k.alpha(k.c.border_focus, 0.98));
            assert_eq!(window.edge, 0.0);

            let screen = dim_style(p, Kind::Screen, 200.0, 120.0, false);
            assert_eq!(screen.veil, 0.0);
            assert_eq!(screen.ring_color, k.c.border_focus);
        }
    }

    #[test]
    fn area_tick_dark_twin_clears_outer_edge_without_overlap() {
        for scale in [1.0_f32, 2.0, 3.0] {
            let pad = 1.0 / scale;
            let (stroke, outset) = tick_metrics(pad);
            let dark_inner = -(outset + pad) + (stroke + 2.0 * pad);
            assert!((dark_inner + AREA_RING).abs() < 1e-5, "scale={scale}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn area_shadow_punches_interior_hole_around_outer_edge() {
        use super::super::tests as classic;
        use super::super::unified_tests::{runtime, sample_bar, unified_state};

        let idle = runtime(
            unified_state(
                classic::aim(Mode::Area, [300.0, 220.0]),
                sample_bar(Purpose::Shot, false),
            ),
            true,
        );
        assert!(idle.presented("area-shadow").is_none());

        let mut aim = classic::aim(Mode::Area, [300.0, 220.0]);
        aim.drag = Some([100.0, 120.0]);
        let mut state = unified_state(aim, sample_bar(Purpose::Shot, false));
        state.backdrop = false;
        let rt = runtime(state, true);
        assert_eq!(
            rt.presented("area-shadow").map(|(r, _)| r),
            Some([99.0, 119.0, 202.0, 102.0])
        );
        let order: Vec<_> = rt.elements().into_iter().filter_map(|e| e.key).collect();
        let shadow_at = order
            .iter()
            .position(|k| k == "area-shadow")
            .expect("area-shadow element");
        let dim_at = order.iter().position(|k| k == "dim").expect("dim element");
        assert!(
            shadow_at < dim_at,
            "area-shadow must paint before dim: {order:?}"
        );
        assert!(
            !rt.core().tree.has_paint_order,
            "area-shadow must keep Rune's tree-order paint fast path"
        );
        let shadow = rt.instances.iter().find(|i| {
            i.params[1] == rune::render::KIND_SHADOW
                && i.uv == [0.0, -2.0, 404.0, 204.0]
                && i.params[2] == 4.0
        });
        assert!(
            shadow.is_some(),
            "expected cutout-hole outer shadow matching the 1 pt edge frame"
        );
    }
}
