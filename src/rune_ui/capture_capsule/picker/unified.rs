//! Labs › Unified capture (macOS): the finer crosshair, lighter veil with
//! corner ticks, compact readout, and bottom capture bar drawn inside the
//! picker overlay.

use std::time::Duration;

#[cfg(target_os = "macos")]
use rune::{Cursor, Tx};
use rune::{El, Live, Spring, TextStyle, Transition, el, row, text};

#[cfg(target_os = "macos")]
use super::super::toolbar;
use super::super::{flow::Mode, glass, surface};
#[cfg(target_os = "macos")]
use super::super::{
    surface::Id,
    view::{label, mark},
};
use super::{BADGE_H, BADGE_PX, Badge, FADE, Kind, POINTER_GAP, PickerState, REACH, WINDOW_RADIUS};
#[cfg(target_os = "macos")]
use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};
#[cfg(target_os = "macos")]
use crate::desktop::i18n::tr;
#[cfg(target_os = "macos")]
use crate::rune_ui::controls::CAPSULE;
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
    /// bottom capture bar since opening or crossing displays.
    #[default]
    Unresolved,
    /// Windows loaded and the pointer is over empty desktop.
    Desktop,
    /// Windows loaded and `id` is the front-most window under the pointer.
    Window(u32),
}

/// Whether the unified bar is aiming a screenshot or a recording.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BarPurpose {
    Shot,
    Record,
}

/// A choice or lifecycle signal emitted by the unified capture bar.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BarAction {
    Purpose(BarPurpose),
    Target(Mode),
    Annotate,
    Close,
    Microphone(String),
    SystemAudio(bool),
    Dragging(bool),
    MenuOpen(bool),
    Dock(Option<(Option<u32>, f32)>),
}

/// The unified capture bar's state inside [`PickerState`].
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone)]
pub(crate) struct Bar {
    pub purpose: BarPurpose,
    pub annotate: bool,
    pub microphone: String,
    pub microphones: Option<Vec<String>>,
    pub system_audio: bool,
    pub over: bool,
    pub menu_open: bool,
    pub act: fn(BarAction),
}

pub(super) const MOVE: Spring = Spring::new(0.065, 0.0);
const VEIL_AREA: f32 = 0.18;
const VEIL_WINDOW: f32 = 0.07;
const VEIL_MIN: f32 = 4.0;
pub(super) const RETICLE: f32 = 22.0;
const POINTER_DISC: f32 = 18.0;
const ARM: f32 = 9.0; // 9 + 4 gap + 9
const ARM_W: f32 = 1.0;
const TICK: f32 = 6.0;
const TICK_MIN_SIDE: f32 = 24.0;
const AREA_RING: f32 = 1.0;
const WINDOW_RING: f32 = 1.0;
const SCREEN_RING: f32 = 1.5;
pub(super) const READOUT_H: f32 = 18.0;
pub(super) const READOUT_PX: f32 = 6.0;
pub(super) const READOUT_GAP: f32 = 12.0;
#[cfg(target_os = "macos")]
const KEYCAP: f32 = 20.0;
/// The keycap sits concentric in its 32 pt button: radius 10 - 6 = `radius.sm`.
#[cfg(target_os = "macos")]
const KEYCAP_INSET: f32 = (toolbar::TOOL_H - KEYCAP) * 0.5;
/// Footprint of the unified capture bar in the bottom overlay dock.
#[cfg(target_os = "macos")]
pub(crate) const BAR_SIZE: (f32, f32) = (toolbar::SIZE.0, CAPSULE.island_h);

impl PickerState {
    pub(super) fn look(&self) -> Look {
        if self.unified.is_some() {
            Look::Unified
        } else {
            Look::Classic
        }
    }

    pub(super) fn pointer_offset(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let half = if self.unified.is_some() {
            RETICLE * 0.5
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

    pub(super) fn reset_unified_over(&mut self) {
        if let Some(bar) = &mut self.unified {
            bar.over = false;
            bar.menu_open = false;
        }
    }

    pub(super) fn unified_menu_open(&self) -> bool {
        self.unified.as_ref().is_some_and(|bar| bar.menu_open)
    }
}

impl super::PickerOverlay {
    /// Atomically applies the session's bar, full-screen badge label, and
    /// target `mode` if `current()` still holds on the main thread.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn open_session_if(
        &self,
        mode: Mode,
        screen_label: &'static str,
        bar: Option<Bar>,
        current: impl FnOnce() -> bool + Send + 'static,
    ) {
        self.overlay.update(move |s, tx| {
            if !current() {
                return;
            }
            *s.annotate.lock().unwrap_or_else(|e| e.into_inner()) = AnnotateAim::Unresolved;
            s.screen_label = screen_label;
            s.unified = bar;
            s.want = Some(mode);
            s.restage();
            tx.wake_after(Duration::ZERO);
        });
    }

    /// Mutates the active unified bar if `current()` still holds on the main thread.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn update_bar_if(
        &self,
        current: impl FnOnce() -> bool + Send + 'static,
        f: impl FnOnce(&mut Bar) + Send + 'static,
    ) {
        self.overlay.update(move |s, tx| {
            if !current() {
                return;
            }
            if let Some(bar) = &mut s.unified {
                f(bar);
                tx.instant();
            }
        });
    }

    /// The bar aims a screenshot or a recording now, as a click on that
    /// segment does (⌘⇧4 and ⌘⇧5 while it's open).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn set_bar_purpose(&self, purpose: BarPurpose) {
        self.overlay.update(move |s, tx| {
            if let Some(bar) = &mut s.unified
                && bar.purpose != purpose
            {
                bar.purpose = purpose;
                tx.animated();
            }
        });
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn annotate_target(&self) -> crate::capture_host::CaptureTarget {
        resolve_annotate_aim(
            *self.annotate.lock().unwrap_or_else(|e| e.into_inner()),
            resolve_window_under_pointer,
        )
    }
}

pub(super) fn resolve_annotate_aim(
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

fn resolve_window_under_pointer() -> Option<u32> {
    let pointer = scrawl_capture::screens::pointer()?;
    let scale = crate::capture_host::pixels_per_point();
    let at = pointer.map(|v| (v / scale) as f32);
    let windows: Vec<super::Window> = scrawl_capture::capture::list_selectable_windows()
        .iter()
        .filter_map(super::Window::from_target)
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

/// The unified dim, outline, tint, and (for dragged areas) corner ticks.
pub(super) fn dim(p: Paint, kind: Kind, [x, y, tw, th]: [f32; 4], tinted: bool) -> El {
    let k = p.k;
    let veil = veil_alpha(kind, tw, th);
    let (radius, ring, ring_color, edge, edge_color, tint) = match kind {
        Kind::None => (
            0.0,
            0.0,
            k.alpha(k.c.white, 0.0),
            0.0,
            k.alpha(k.c.black, 0.0),
            k.alpha(k.c.white, 0.0),
        ),
        Kind::Area => (
            0.0,
            AREA_RING,
            k.alpha(k.c.white, 0.96),
            p.hair,
            k.alpha(k.c.black, 0.34),
            k.alpha(k.c.white, 0.0),
        ),
        Kind::Window => (
            WINDOW_RADIUS,
            WINDOW_RING,
            k.alpha(k.c.border_focus, 0.98),
            0.0,
            k.alpha(k.c.black, 0.0),
            k.alpha(k.c.border_focus, if tinted { 0.11 } else { 0.0 }),
        ),
        Kind::Screen => (
            0.0,
            SCREEN_RING,
            k.c.border_focus,
            0.0,
            k.alpha(k.c.black, 0.0),
            k.alpha(k.c.border_focus, if tinted { 0.07 } else { 0.0 }),
        ),
    };
    let mut target = el()
        .key("target")
        .trace_name("target")
        .absolute(REACH, REACH)
        .size(tw, th)
        .radius(radius)
        .fill(tint)
        .child(
            el().trace_name("edge")
                .absolute(-edge, -edge)
                .size(tw + 2.0 * edge, th + 2.0 * edge)
                .radius(radius)
                .border(edge, edge_color)
                .child(
                    el().trace_name("ring")
                        .absolute(edge, edge)
                        .size(tw, th)
                        .radius(radius)
                        .border(ring, ring_color),
                ),
        );
    if kind == Kind::Area && tw >= TICK_MIN_SIDE && th >= TICK_MIN_SIDE {
        target = add_ticks(target, p, tw, th);
    }
    el().key("dim")
        .trace_name("dim")
        .absolute(x - REACH, y - REACH)
        .size(tw + 2.0 * REACH, th + 2.0 * REACH)
        .radius(radius + REACH)
        .border(REACH, k.alpha(k.c.black, veil))
        .child(target)
}

/// Four outside corner ticks (`TICK × TICK`) over one-pixel larger dark twins.
fn add_ticks(mut target: El, p: Paint, tw: f32, th: f32) -> El {
    let k = p.k;
    let light = k.alpha(k.c.white, 0.96);
    let dark = k.alpha(k.c.black, 0.34);
    let pad = p.hair;
    // 1.5 pt strokes 2.5 pt out on Retina; whole pixels (1 and 3) on a 1x display.
    let (stroke, outset) = (2.0 - pad, 2.0 + pad);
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

/// Finer 22 × 22 crosshair with four 9 × 1 white arms over dark twins one
/// device pixel larger (even on 1x displays) and a 4 pt open centre.
pub(super) fn reticle(p: Paint) -> El {
    let k = p.k;
    let white = k.c.white;
    let dark = k.alpha(k.c.black, 0.5);
    // On a 1x display the arms move half a point onto the pointer's own pixel.
    let nudge = (p.hair - 0.5).max(0.0);
    let arm_off = (RETICLE - ARM_W) * 0.5 + nudge;
    let far = RETICLE - ARM + 2.0 * nudge;
    let arms = [
        (0.0, arm_off, ARM, ARM_W),
        (far, arm_off, ARM, ARM_W),
        (arm_off, 0.0, ARM_W, ARM),
        (arm_off, far, ARM_W, ARM),
    ];
    let mut box_el = el()
        .key("reticle")
        .trace_name("reticle")
        .absolute(0.0, 0.0)
        .size(RETICLE, RETICLE)
        .a11y_hidden();
    for (ax, ay, aw, ah) in arms {
        box_el = box_el.child(
            el().absolute(ax - p.hair, ay - p.hair)
                .size(aw + 2.0 * p.hair, ah + 2.0 * p.hair)
                .fill(dark),
        );
    }
    for (ax, ay, aw, ah) in arms {
        box_el = box_el.child(el().absolute(ax, ay).size(aw, ah).fill(white));
    }
    box_el
}

/// Area readout (18 pt, `radius.sm`, tabular `small_medium`) or Window/Screen
/// tag (22 pt pill, `p.strong()`), both wearing the house glass/frosted recipe.
pub(super) fn badge(p: Paint, badge: &Badge, alpha: &Live<f32>, reduced: bool) -> El {
    let k = p.k;
    let [bx, by, bw, bh] = badge.rect;
    let readout = badge.key == "size";
    let (radius, px, style) = if readout {
        (k.radius.sm, READOUT_PX, p.tabular(k.ty.small_medium))
    } else {
        (bh * 0.5, BADGE_PX, p.strong())
    };
    let swap = Transition::blur(if reduced {
        0.0
    } else {
        super::super::PRESENCE_BLUR
    })
    .combined(Transition::scale(if reduced { 1.0 } else { 0.96 }))
    .springs(rune::SpringPair::new(
        FADE,
        super::super::tuning::get().content_out,
    ));
    let mut pill = row()
        .key("badge")
        .trace_name("badge")
        .absolute(bx, by)
        .size(bw, bh)
        .radius(radius)
        .live_opacity(alpha.smooth(FADE));
    if glass::on() {
        pill = glass::shell(pill, glass::Lift::Pill);
    } else {
        pill = pill.fill(k.c.bg_base).border(p.hair, k.c.border_weak);
        for shadow in &k.elevation.floating {
            pill = pill.box_shadow(*shadow);
        }
    }
    pill.child(
        el().key("badge-clip")
            .absolute(0.0, 0.0)
            .size(bw, bh)
            .clip_rounded(radius)
            .child(
                el().key(format!("text:{}", badge.key))
                    .absolute(px, 0.0)
                    .size((bw - 2.0 * px).max(0.0), bh)
                    .child(
                        row()
                            .center()
                            .size((bw - 2.0 * px).max(0.0), bh)
                            .child(text(&badge.text).font(style).color(p.text())),
                    )
                    .transition(swap),
            ),
    )
}

/// Compact 18 pt pointer disc for Window and Full screen modes: a small camera
/// silhouette for Screenshot or a crisp record dot for Record.
fn window_pointer(p: Paint, purpose: BarPurpose) -> El {
    let k = p.k;
    let shift = (RETICLE - POINTER_DISC) * 0.5;
    let mut disc = el()
        .key("camera")
        .trace_name("camera")
        .absolute(shift, shift)
        .size(POINTER_DISC, POINTER_DISC)
        .radius(POINTER_DISC * 0.5)
        .fill(k.c.bg_base)
        .border(p.hair, k.c.border_base)
        .a11y_hidden();
    for shadow in &k.elevation.raised {
        disc = disc.box_shadow(*shadow);
    }
    match purpose {
        BarPurpose::Shot => {
            let ink = p.text();
            disc.child(
                el().absolute(7.0, 4.75)
                    .size(4.0, 1.25)
                    .corners([0.75, 0.75, 0.0, 0.0])
                    .fill(ink),
            )
            .child(
                el().trace_name("camera-body")
                    .absolute(4.0, 6.0)
                    .size(10.0, 7.0)
                    .radius(1.75)
                    .fill(ink)
                    .child(
                        el().absolute(2.75, 1.25)
                            .size(4.5, 4.5)
                            .radius(2.25)
                            .fill(k.c.bg_base)
                            .child(
                                el().absolute(1.25, 1.25)
                                    .size(2.0, 2.0)
                                    .radius(1.0)
                                    .fill(ink),
                            ),
                    ),
            )
        }
        BarPurpose::Record => disc.child(
            el().trace_name("record-dot")
                .absolute(5.5, 5.5)
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(p.danger()),
        ),
    }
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
    let dragging = s.aim.as_ref().is_some_and(|aim| aim.drag.is_some());
    let pointer = if mode == Some(Mode::Area) {
        reticle(p)
            .live_offset(&s.camera)
            .opacity(if s.scene.on && !dragging && !bar_state.over {
                1.0
            } else {
                0.0
            })
            .opacity_motion(FADE)
    } else {
        window_pointer(p, bar_state.purpose)
            .live_offset(&s.camera)
            .opacity(if s.scene.on && !bar_state.over {
                1.0
            } else {
                0.0
            })
            .opacity_motion(FADE)
    };
    root.child(layer.child(badge(gp, &s.badge, &s.badge_alpha, reduced)))
        .child(pointer)
        .child(bar(gp, s, bar_state))
}

#[cfg(not(target_os = "macos"))]
pub(super) fn bar(_p: Paint, _s: &PickerState, _bar: &Bar) -> El {
    el()
}

/// The unified capture bar resting at the bottom of the display.
#[cfg(target_os = "macos")]
pub(super) fn bar(p: Paint, s: &PickerState, bar: &Bar) -> El {
    let k = p.k;
    let [w, h] = s.scene.size;
    let visible = s.scene.on && s.aim.as_ref().is_none_or(|aim| aim.drag.is_none());
    let mut island = row()
        .key("unified-island")
        .h(CAPSULE.island_h)
        .px(CAPSULE.chip_inset)
        .gap(2.0)
        .center_y()
        .radius(CAPSULE.radius);
    if glass::on() {
        island = glass::shell(island, glass::Lift::Pill);
    } else {
        island = island.fill(k.c.bg_base).border(p.hair, k.c.border_weak);
        for shadow in &k.elevation.overlay {
            island = island.box_shadow(*shadow);
        }
    }
    let purpose = if bar.annotate {
        bar.purpose
    } else {
        BarPurpose::Shot
    };
    island = island.child(close_button(p));
    if bar.annotate {
        island = island.child(purpose_track(p, purpose).ml(toolbar::GROUP_GAP));
    }
    island = island.child(target_track(p, s, purpose).ml(toolbar::GROUP_GAP));
    if bar.annotate && purpose == BarPurpose::Record {
        island = island.child(sound_button(p, bar).ml(toolbar::GROUP_GAP));
    }
    if bar.annotate {
        island = island.child(annotate_button(p).ml(toolbar::GROUP_GAP));
    }
    let island = island
        .role("group")
        .label(tr("Capture bar"))
        .hit()
        .cursor(Cursor::Default)
        .on_background_press(|_: &mut PickerState| {})
        .on_hover_change(|s: &mut PickerState, inside, tx| {
            if let Some(bar) = &mut s.unified
                && bar.over != inside
            {
                bar.over = inside;
                tx.instant();
            }
        })
        .opacity(if visible { 1.0 } else { 0.0 })
        .opacity_motion(FADE);
    row()
        .key("unified-bar")
        .absolute(0.0, h - toolbar::MARGIN - CAPSULE.island_h)
        .size(w, CAPSULE.island_h)
        .center()
        .child(island)
}

#[cfg(target_os = "macos")]
fn close_button(p: Paint) -> El {
    row()
        .key("close")
        .size(toolbar::TOOL_H, toolbar::TOOL_H)
        .center()
        .radius(toolbar::TOOL_RADIUS)
        .hover(p.k.c.hover)
        .press(p.k.c.pressed)
        .child(
            rune::icon(p.k.glyph.close, toolbar::ICON)
                .color(p.muted())
                .a11y_hidden(),
        )
        .role("button")
        .label(tr("Close"))
        .help(tr("Close"))
        .hit()
        .on_press(|s: &mut PickerState| s.bar_act(BarAction::Close))
}

#[cfg(target_os = "macos")]
fn purpose_track(p: Paint, active: BarPurpose) -> El {
    let mut track = toolbar::track(p, "purpose", tr("Capture"));
    for (purpose, key, name) in [
        (BarPurpose::Shot, "shot", tr("Screenshot")),
        (BarPurpose::Record, "record", tr("Record")),
    ] {
        let on = active == purpose;
        let fg = if on { p.text() } else { p.muted() };
        let mut seg = toolbar::segment(p, on)
            .key(key)
            .px(12.0)
            .center()
            .child(label(name, surface::medium(), fg).a11y_hidden());
        if !on {
            seg = seg.hover(p.k.c.hover).press(p.k.c.pressed);
        }
        track = track.child(seg.role("radio").label(name).checked(on).hit().on_press(
            move |s: &mut PickerState| {
                s.bar_act(BarAction::Purpose(purpose));
            },
        ));
    }
    track
}

#[cfg(target_os = "macos")]
fn target_track(p: Paint, s: &PickerState, purpose: BarPurpose) -> El {
    let active = s.want.or_else(|| s.aim.as_ref().map(|aim| aim.mode));
    let group_name = match purpose {
        BarPurpose::Shot => tr("Screenshot"),
        BarPurpose::Record => tr("Record"),
    };
    let mut track = toolbar::track(p, "targets", group_name);
    for (mode, key, name) in [
        (Mode::Area, "area", tr("Area")),
        (Mode::Window, "window", tr("Window")),
        (Mode::Screen, "screen", tr("Full screen")),
    ] {
        let on = active == Some(mode);
        let fg = if on { p.text() } else { p.muted() };
        let mut seg = toolbar::segment(p, on)
            .key(key)
            .w(toolbar::SEGMENT.0)
            .center()
            .child(mark(Id::Mode(mode), toolbar::KIND_ICON, fg).a11y_hidden());
        if !on {
            seg = seg.hover(p.k.c.hover).press(p.k.c.pressed);
        }
        track = track.child(
            seg.role("radio")
                .label(name)
                .help(name)
                .checked(on)
                .hit()
                .on_press(move |s: &mut PickerState| {
                    s.bar_act(BarAction::Target(mode));
                }),
        );
    }
    track
}

#[cfg(target_os = "macos")]
fn sound_button(p: Paint, bar: &Bar) -> El {
    let microphone = bar.microphone != RECORD_MICROPHONE_NONE;
    let mic_label = match bar.microphone.as_str() {
        RECORD_MICROPHONE_NONE => tr("No microphone"),
        RECORD_MICROPHONE_DEFAULT => tr("Microphone"),
        name => name,
    };
    let name = match (microphone, bar.system_audio) {
        (true, true) => format!("{mic_label}, {}", tr("Computer audio")),
        (true, false) => mic_label.to_owned(),
        (false, true) => tr("Computer audio").to_owned(),
        (false, false) => tr("No microphone").to_owned(),
    };
    let fg = if microphone || bar.system_audio {
        p.text()
    } else {
        p.muted()
    };
    let glyph = if microphone {
        &crate::rune_ui::icons::MIC
    } else {
        &crate::rune_ui::icons::MIC_OFF
    };
    let mut button = toolbar::menu_button(p, "audio", name)
        .child(rune::icon(glyph, toolbar::ICON).color(fg).a11y_hidden());
    if bar.system_audio {
        button = button.child(
            rune::icon(&rune_theme_opencode::icons::WAVEFORM, toolbar::WAVEFORM)
                .color(fg)
                .a11y_hidden(),
        );
    }
    button
        .child(toolbar::chevron(p).a11y_hidden())
        .on_press_tx(|s: &mut PickerState, tx| audio_menu(s, tx))
}

#[cfg(target_os = "macos")]
fn audio_menu(s: &mut PickerState, tx: &mut Tx) {
    let menu = {
        let Some(bar) = &mut s.unified else {
            return;
        };
        let microphones = bar.microphones.as_deref().unwrap_or(&[]);
        let menu = toolbar::audio_popup(&bar.microphone, microphones, bar.system_audio);
        bar.menu_open = true;
        menu
    };
    s.bar_act(BarAction::MenuOpen(true));
    tx.popup_menu(menu, "audio", |s: &mut PickerState, picked, _| {
        if let Some(bar) = &mut s.unified {
            bar.menu_open = false;
        }
        s.bar_act(BarAction::MenuOpen(false));
        let Some(bar) = &mut s.unified else {
            return;
        };
        let action = match toolbar::audio_choice(picked, bar.system_audio) {
            Some(toolbar::AudioChoice::SystemAudio(on)) => {
                bar.system_audio = on;
                BarAction::SystemAudio(on)
            }
            Some(toolbar::AudioChoice::Microphone(name)) => {
                bar.microphone.clone_from(&name);
                BarAction::Microphone(name)
            }
            None => return,
        };
        s.bar_act(action);
    });
}

#[cfg(target_os = "macos")]
fn annotate_button(p: Paint) -> El {
    let k = p.k;
    let keycap = row()
        .size(KEYCAP, KEYCAP)
        .center()
        .radius(k.radius.sm)
        .fill(k.c.layer_02)
        .a11y_hidden()
        .child(
            text("⇧")
                .font(k.ty.small_medium)
                .color(p.muted())
                .group_color(p.text()),
        );
    row()
        .key("annotate")
        .h(toolbar::TOOL_H)
        .pl(KEYCAP_INSET)
        .pr(12.0)
        .gap(KEYCAP_INSET)
        .center_y()
        .radius(toolbar::TOOL_RADIUS)
        .hover_group()
        .hover(k.c.hover)
        .press(k.c.pressed)
        .child(keycap)
        .child(
            text(tr("Annotate"))
                .font(p.row_title())
                .color(p.muted())
                .group_color(p.text())
                .a11y_hidden(),
        )
        .role("button")
        .label(tr("Annotate"))
        .help(tr("Hold Shift to annotate"))
        .hit()
        .on_press(|s: &mut PickerState| s.bar_act(BarAction::Annotate))
}
