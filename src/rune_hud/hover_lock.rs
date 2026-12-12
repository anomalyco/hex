//! Hover Lock -> Submit controls for the dictation HUD overlay (Labs › Liquid
//! Glass HUD, macOS). Runs strictly while recording on a non-island pill when
//! the lab is enabled: Lock while holding a hold-to-talk shortcut, Submit once
//! hands-free (never while transcribing or hidden), using `OverlayInput::Regions`
//! so hover and clicks never steal app focus or block clicks anywhere else.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use rune::{Color, Cursor, Cx, El, Icon, LiveRegion, OverlayHandle, OverlayInput, Transition, el};

use super::spring::{REDUCED_FADE, Spec, Spring};
use super::{Hud, HudEvent, WINDOW};
use crate::desktop::i18n::tr;
use crate::dictation::indicator::DotFrame;
use crate::rune_hud::hud_placement::Layout;

/// Snappy spring for revealing and hiding the right hover wing.
const HOVER_SPRING: Spec = Spec::new(0.24, 0.14);

/// Button circle diameter inside the 26 pt pill.
const BTN_SIZE: f32 = 22.0;
/// Outer horizontal inset from the pill cap to the adjacent button edge.
const BTN_END_INSET: f32 = 3.0;
/// Extra wing room for the 22 pt Lock / Submit button (3 pt + 22 pt + 3 pt).
pub(super) const SINGLE_WING: f32 = 28.0;
/// Pointer halo around the pill (and expanded wing) sensed by
/// `hud-hover-zone` while recording.
const HOVER_HALO: f32 = 8.0;

/// How long after Lock a click on Submit (in the same place) is taken as the
/// rest of a double click and ignored.
pub(super) const SUBMIT_GUARD: Duration = Duration::from_millis(400);

/// Whether the pointer is currently hovering the live recording HUD while
/// Labs › Liquid Glass HUD is enabled, so clicking Lock within
/// `MINIMUM_HOLD_DURATION` is never mistaken for a chord.
static POINTER_OVER_HUD: AtomicBool = AtomicBool::new(false);

pub(crate) fn pointer_over_hud() -> bool {
    POINTER_OVER_HUD.load(Ordering::Acquire)
}

pub(super) fn set_pointer_over_hud(over: bool) {
    POINTER_OVER_HUD.store(over, Ordering::Release);
}

static LOCK_ICON: Icon = Icon {
    name: "hex-hud-lock",
    view: 16.0,
    body: concat!(
        r#"<rect x="3.5" y="7.2" width="9" height="6.3" rx="1.8" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
        r#"<path d="M5.4 7.2V5.3a2.6 2.6 0 0 1 5.2 0v1.9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
    ),
};

static SUBMIT_ICON: Icon = Icon {
    name: "hex-hud-submit",
    view: 16.0,
    body: r#"<path d="M3.6 8.4l3 3 5.8-6.6" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Hover Lock -> Submit animation and overlay input state owned by `Hud`.
///
/// Defaults to `OverlayInput::None` (zero AppKit event monitors when idle,
/// transcribing, hidden, or when Labs › Liquid Glass HUD is off). While
/// recording with the lab on, `OverlayInput::Regions` stays armed with zero
/// `.hit()` regions while unhovered (100% click-through), avoiding Rune's
/// dedicated 120 Hz region-polling timer and eliminating Hex's duplicate
/// `NSEvent::mouseLocation()` hover polling while Rune's shared mouse-move
/// monitors (and visible event-loop turns) drive `El::on_hover_change`.
pub(super) struct HoverState {
    pub(super) hovered: bool,
    pub(super) spring: Spring,
    pub(super) input_mode: OverlayInput,
    /// Whether the last `view()` emitted visible hover controls. When `false`,
    /// the compositor runs only the Metal/wgpu HUD pass and skips Rune's UI pass.
    ui_built: AtomicBool,
    /// Whether the last `view()` mounted `hud-hover-zone`.
    zone_mounted: AtomicBool,
    /// The `hover_sensor` rect (`[x, y, w, h]` bit-packed) mounted by the last `view()`.
    mounted_sensor: [AtomicU32; 4],
    /// Whether the last `view()` showed Submit rather than Lock.
    last_view_submit: AtomicBool,
    /// When Lock was clicked on the HUD, for [`SUBMIT_GUARD`].
    pub(super) locked_at: Option<Instant>,
}

impl Default for HoverState {
    fn default() -> Self {
        Self {
            hovered: false,
            spring: Spring::at(0.0),
            input_mode: OverlayInput::None,
            ui_built: AtomicBool::new(false),
            zone_mounted: AtomicBool::new(false),
            mounted_sensor: std::array::from_fn(|_| AtomicU32::new(0)),
            last_view_submit: AtomicBool::new(false),
            locked_at: None,
        }
    }
}

impl HoverState {
    /// Updates the overlay's `OverlayInput` mode only on an actual transition.
    pub(super) fn set_input(
        &mut self,
        next: OverlayInput,
        overlay: Option<&OverlayHandle<Hud>>,
    ) -> bool {
        if self.input_mode == next {
            return false;
        }
        self.input_mode = next;
        if let Some(overlay) = overlay {
            overlay.set_input(next);
        }
        true
    }

    /// Steps the hover spring inside the 120 Hz Metal compositor, keeping
    /// `OverlayInput::Regions` armed while `can_hover` is true and disarming
    /// back to `OverlayInput::None` otherwise. Returns `true` only when spring
    /// motion actually changed or settled so normal unhovered frames never
    /// rebuild `view()`.
    pub(super) fn step_spring(
        &mut self,
        can_hover: bool,
        dt: f32,
        reduce: bool,
        overlay: Option<&OverlayHandle<Hud>>,
    ) -> bool {
        if can_hover {
            self.set_input(OverlayInput::Regions, overlay);
        } else {
            self.disarm(overlay);
        }
        let target = if self.hovered && can_hover { 1.0 } else { 0.0 };
        let prev_x = self.spring.x;
        let was_animating = self.animating();
        if !was_animating && (prev_x - target).abs() < 1e-3 {
            return false;
        }
        let spec = if reduce { REDUCED_FADE } else { HOVER_SPRING };
        self.spring.step_to(target, spec, dt);
        if (self.spring.x - target).abs() < 1e-3 && self.spring.v.abs() < 1e-3 {
            self.spring.jump(target);
        }
        (self.spring.x - prev_x).abs() > 1e-4 || (was_animating && !self.animating())
    }

    /// Disarms hover and hit-region input immediately while letting the wing
    /// spring smoothly retract to zero.
    pub(super) fn disarm(&mut self, overlay: Option<&OverlayHandle<Hud>>) {
        self.hovered = false;
        POINTER_OVER_HUD.store(false, Ordering::Release);
        self.set_input(OverlayInput::None, overlay);
    }

    /// Resets hover completely when the HUD hides so the next show starts clean.
    pub(super) fn reset(&mut self, overlay: Option<&OverlayHandle<Hud>>) {
        self.disarm(overlay);
        self.spring.jump(0.0);
        self.locked_at = None;
    }

    pub(super) fn animating(&self) -> bool {
        (self.spring.x - self.spring.target).abs() > 1e-3 || self.spring.v.abs() > 1e-3
    }

    /// Whether hover controls should be present in `view()`.
    pub(super) fn ui_visible(&self) -> bool {
        self.hovered || self.alpha() > 0.01
    }

    /// Whether the last `view()` build emitted visible hover controls.
    pub(super) fn ui_built(&self) -> bool {
        self.ui_built.load(Ordering::Acquire)
    }

    /// Whether the last `view()` build mounted `hud-hover-zone`.
    pub(super) fn zone_mounted(&self) -> bool {
        self.zone_mounted.load(Ordering::Acquire)
    }

    /// Whether `next` shifted materially from the `hover_sensor` last mounted by `view()`.
    pub(super) fn sensor_moved(&self, next: [f32; 4]) -> bool {
        self.mounted_sensor.iter().zip(next).any(|(slot, value)| {
            (f32::from_bits(slot.load(Ordering::Acquire)) - value).abs() > 0.25
        })
    }

    fn clear_view_flags(&self) {
        self.ui_built.store(false, Ordering::Release);
        self.zone_mounted.store(false, Ordering::Release);
    }

    fn record_zone(&self, sensor: [f32; 4], ui_visible: bool) {
        for (slot, value) in self.mounted_sensor.iter().zip(sensor) {
            slot.store(value.to_bits(), Ordering::Release);
        }
        self.zone_mounted.store(true, Ordering::Release);
        self.ui_built.store(ui_visible, Ordering::Release);
    }

    fn record_retracting(&self) {
        self.zone_mounted.store(false, Ordering::Release);
        self.ui_built.store(true, Ordering::Release);
    }

    /// Whether live hands-free state changed while hover controls are shown.
    pub(super) fn view_submit_stale(&self, submit: bool) -> bool {
        self.hovered && self.last_view_submit.load(Ordering::Acquire) != submit
    }

    /// Expansion factor (may slightly overshoot 1.0 on spring bounce).
    pub(super) fn progress(&self) -> f32 {
        self.spring.x.clamp(0.0, 1.12)
    }

    /// Clamped 0..1 opacity / reveal factor.
    pub(super) fn alpha(&self) -> f32 {
        self.spring.x.clamp(0.0, 1.0)
    }
}

/// Resolved window-space geometry (top-left origin, points) for the pill,
/// right wing extension, Lock/Submit button, and hover sensor.
#[derive(Clone, Copy, Debug)]
pub(super) struct WingGeom {
    /// Extra pill width added to the right of the dot field (unscaled plate pt).
    pub(super) right_ext: f32,
    /// Main pill bounding rect `[x, y, w, h]` in window points.
    #[cfg(test)]
    pub(super) pill_rect: [f32; 4],
    /// Lock / Submit button rect `[x, y, w, h]` in window points.
    pub(super) action_btn: Option<[f32; 4]>,
    /// Hover-sensor rect `[x, y, w, h]` covering pill (+ target right wing + halo).
    pub(super) hover_sensor: [f32; 4],
}

impl WingGeom {
    pub(super) fn compute(
        frame: &DotFrame,
        layout: Layout,
        enabled: bool,
        progress: f32,
        hovered: bool,
    ) -> Self {
        let pose = &frame.pose;
        let t = if enabled { progress.max(0.0) } else { 0.0 };
        let right_ext = if enabled { SINGLE_WING * t } else { 0.0 };

        let fit = layout.fit.max(0.01);
        let scale = pose.scale.max(0.001) * fit;
        let win_cx = WINDOW.0 * 0.5;
        let win_cy = WINDOW.1 * 0.5;

        let mut base_cx = layout.center[0];
        if layout.anchor_left {
            base_cx += pose.width * fit * 0.5;
        }
        let pill_dx = right_ext * 0.5;
        let pill_cx = win_cx + base_cx + pill_dx * scale;
        let pill_cy = win_cy + layout.center[1];

        let pill_w = (pose.width + right_ext) * scale;
        let pill_h = pose.height * scale;
        let pill_x = pill_cx - pill_w * 0.5;
        let pill_y = pill_cy - pill_h * 0.5;
        #[cfg(test)]
        let pill_rect = [pill_x, pill_y, pill_w, pill_h];

        let btn = BTN_SIZE * scale;
        let inset = BTN_END_INSET * scale;
        let btn_y = pill_cy - btn * 0.5;
        let action_btn = (enabled && t > 0.02).then(|| {
            let lock_x = pill_x + pill_w - inset - btn;
            [lock_x, btn_y, btn, btn]
        });

        // Tight 8 pt halo around the pill while unhovered; once hovered, spans
        // the full target right-wing extent so moving toward Lock / Submit
        // mid-animation never drops hover.
        let target_right_ext = if enabled && hovered { SINGLE_WING } else { 0.0 };
        let extra_right = (target_right_ext - right_ext).max(0.0) * scale;
        let min_x = (pill_x - HOVER_HALO).max(0.0);
        let max_x = (pill_x + pill_w + extra_right + HOVER_HALO).min(WINDOW.0);
        let min_y = (pill_y - HOVER_HALO).max(0.0);
        let max_y = (pill_y + pill_h + HOVER_HALO).min(WINDOW.1);
        let hover_sensor = [
            min_x,
            min_y,
            (max_x - min_x).max(0.0),
            (max_y - min_y).max(0.0),
        ];

        Self {
            right_ext,
            #[cfg(test)]
            pill_rect,
            action_btn,
            hover_sensor,
        }
    }
}

/// The HUD overlay's Rune view. While Labs › Liquid Glass HUD is on and a
/// recording pill can hover-lock, mounts `hud-hover-zone` with
/// `on_hover_change` (omitting `.hit()` and all visual children while
/// unhovered so paint instances stay empty and the compositor skips Rune's UI
/// GPU pass). Once recording ends, `hud-hover-zone` unmounts immediately so
/// Rune clears its hovered path (allowing a rapid restart under a stationary
/// pointer to re-enter hover), while any retracting button keeps animating out
/// directly on `root`.
pub(super) fn view(hud: &Hud, _cx: &mut Cx<Hud>) -> El {
    let status = hud.model.status().map_or("", tr);
    let root = el()
        .key("hud")
        .w_full()
        .h_full()
        .role("status")
        .label(status)
        .description(tr("Dictation"))
        .live_region(LiveRegion::Polite);

    let can_hover = hud.can_hover_lock();
    let ui_visible = hud.hover.ui_visible();
    if !crate::labs::liquid_glass_hud()
        || crate::labs::classic_indicator()
        || !(can_hover || ui_visible)
    {
        hud.hover.clear_view_flags();
        return root;
    }

    let Some(frame) = &hud.drawn else {
        hud.hover.clear_view_flags();
        return root;
    };
    let pose = &frame.pose;
    if pose.opacity <= 0.005 {
        hud.hover.clear_view_flags();
        return root;
    }

    let geom = WingGeom::compute(
        frame,
        hud.layout,
        true,
        hud.hover.progress(),
        hud.hover.hovered,
    );
    let action_btn = ui_visible.then(|| {
        // A wing closing after Submit keeps Submit's glyph: nothing records any
        // more, and Lock would flash in its place as it goes.
        let submit = if can_hover {
            hud.model.is_hands_free()
        } else {
            hud.hover.last_view_submit.load(Ordering::Acquire)
        };
        hud.hover.last_view_submit.store(submit, Ordering::Release);

        let hover_alpha = hud.hover.alpha();
        let clickable = can_hover && hover_alpha > 0.25;
        let reveal = button_reveal(hover_alpha);
        let btn_opacity = pose.opacity * reveal;
        let btn_scale = 0.78 + 0.22 * reveal;
        (submit, btn_opacity, btn_scale, clickable)
    });

    if can_hover {
        hud.hover.record_zone(geom.hover_sensor, ui_visible);
        let [hx, hy, hw, hh] = geom.hover_sensor;
        let mut zone = el()
            .key("hud-hover-zone")
            .role("none")
            .absolute(hx, hy)
            .size(hw, hh)
            .transition(Transition::none())
            .on_hover_change(|hud: &mut Hud, inside, _| hud.set_hovered(inside));
        if hud.hover.hovered {
            // A native hit region: without one the panel ignores the mouse
            // everywhere and a click on Lock or Submit lands in the app underneath.
            zone = zone.hit();
        }
        if let (Some((submit, btn_opacity, btn_scale, clickable)), Some([bx, by, bw, bh])) =
            (action_btn, geom.action_btn)
        {
            let rect = [bx - hx, by - hy, bw, bh];
            zone = zone.child(hud_action_button(
                submit,
                rect,
                btn_opacity,
                btn_scale,
                clickable,
            ));
        }
        return root.child(zone);
    }

    hud.hover.record_retracting();
    if let (Some((submit, btn_opacity, btn_scale, clickable)), Some(rect)) =
        (action_btn, geom.action_btn)
    {
        return root.child(hud_action_button(
            submit,
            rect,
            btn_opacity,
            btn_scale,
            clickable,
        ));
    }
    root
}

impl Hud {
    /// Hover controls show only while Labs › Liquid Glass HUD is on and the
    /// HUD is recording on a non-island pill: Lock while holding, Submit once
    /// hands-free (never while transcribing, processing, or hidden).
    pub(super) fn can_hover_lock(&self) -> bool {
        crate::labs::liquid_glass_hud()
            && !crate::labs::classic_indicator()
            && self.is_shown()
            && (self.model.is_holding() || self.model.is_hands_free())
            && self.layout.island.is_none()
            && self.drawn.as_ref().is_some_and(|d| d.pose.opacity > 0.15)
    }

    /// Updates hover state from Rune's `on_hover_change`, keeping
    /// `OverlayInput::Regions` armed on pointer leave while recording so
    /// hover can re-enter on a settled pill.
    pub(super) fn set_hovered(&mut self, inside: bool) {
        let was_hovered = self.hover.hovered;
        if !self.can_hover_lock() {
            self.hover.disarm(self.this.as_ref());
        } else if was_hovered != inside {
            self.hover.hovered = inside;
            set_pointer_over_hud(inside);
        }
        if was_hovered != self.hover.hovered {
            self.animating.store(true, Ordering::Release);
        }
    }

    /// Locks the held recording hands-free. The wing stays open under the
    /// pointer and Lock turns into Submit.
    pub(super) fn lock_active(&mut self) {
        if !crate::labs::liquid_glass_hud() {
            return;
        }
        self.model.set_holding(false);
        self.hover.locked_at = Some(Instant::now());
        self.animating.store(true, Ordering::Release);
        #[cfg(target_os = "macos")]
        if let Some(runtime) = crate::macos_rune::runtime() {
            let _ = runtime.recognition(crate::recognition::RecognitionControl::LockActive);
        }
    }

    /// Submit: finishes a hands-free recording and transcribes it, as
    /// `hex dictation stop` does; never cancels. A click right after Lock (a
    /// double click) is ignored. HUD Lab's demo plays processing then done.
    pub(super) fn submit_active(&mut self) {
        if !crate::labs::liquid_glass_hud() {
            return;
        }
        if self
            .hover
            .locked_at
            .is_some_and(|at| at.elapsed() < SUBMIT_GUARD)
        {
            return;
        }
        self.hover.disarm(self.this.as_ref());
        self.animating.store(true, Ordering::Release);
        if self.model.is_demo() {
            self.handle(HudEvent::Submitted { job_id: 0 });
            self.handle(HudEvent::JobCompleted { job_id: 0 });
        } else {
            #[cfg(target_os = "macos")]
            if let Some(runtime) = crate::macos_rune::runtime() {
                let (tx, _rx) = std::sync::mpsc::sync_channel(1);
                let _ = runtime.recognition(crate::recognition::RecognitionControl::Capture {
                    action: crate::control::CaptureAction::Stop,
                    print: None,
                    raw: false,
                    microphone: None,
                    reply: tx,
                });
            }
        }
    }
}

/// Fades the button in once the wing has grown enough room clear of the dots.
fn button_reveal(t: f32) -> f32 {
    let x = ((t - 0.5) / (0.95 - 0.5)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
    Color { r, g, b, a }
}

fn hud_action_button(
    submit: bool,
    rect: [f32; 4],
    opacity: f32,
    scale: f32,
    clickable: bool,
) -> El {
    let (key, glyph, label) = if submit {
        (
            "hud-submit-btn",
            &SUBMIT_ICON,
            tr("Finish and transcribe dictation"),
        )
    } else {
        ("hud-lock-btn", &LOCK_ICON, tr("Lock dictation hands-free"))
    };
    let [x, y, w, h] = rect;
    let mut btn = el()
        .key(key)
        .role("button")
        .label(label)
        .absolute(x, y)
        .size(w, h)
        .radius(h * 0.5)
        .center()
        .opacity(opacity)
        .scale(scale)
        .transition(Transition::none())
        .child(
            rune::icon(glyph, (h * 0.57).round())
                .key("glyph")
                .color(rgba(1.0, 1.0, 1.0, 0.92))
                .transition(Transition::none())
                .a11y_hidden(),
        );

    if clickable {
        btn = btn
            .cursor(Cursor::Pointer)
            .hover(rgba(1.0, 1.0, 1.0, 0.18))
            .press(rgba(1.0, 1.0, 1.0, 0.28));
        btn = if submit {
            btn.on_press(|hud: &mut Hud| hud.submit_active())
        } else {
            btn.on_press(|hud: &mut Hud| hud.lock_active())
        };
    }
    btn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rune_hud::dot_scope::{Pose, Tuning};

    fn sample_frame() -> DotFrame {
        DotFrame {
            pose: Pose {
                width: 112.0,
                height: 26.0,
                opacity: 1.0,
                scale: 1.0,
                softness: 0.0,
                cool: 0.0,
                fail: 0.0,
                glow: 0.0,
                grid: 1.0,
                live: 1.0,
                reveal: 1.0,
                level: 0.5,
                clock: 0.0,
                done: 0.0,
                shift: 0.0,
            },
            tuning: Tuning::default(),
            columns: 43,
            rows: 9,
            dots: Vec::new(),
        }
    }

    #[test]
    fn disabled_never_widens_or_shows_controls() {
        let frame = sample_frame();
        let geom = WingGeom::compute(&frame, Layout::default(), false, 1.0, true);
        assert_eq!(geom.right_ext, 0.0);
        assert!(geom.action_btn.is_none());
        assert!((geom.pill_rect[2] - 112.0).abs() < 1e-4);
    }

    #[test]
    fn enabled_widens_right_wing_for_lock_or_submit_button() {
        let frame = sample_frame();
        let geom = WingGeom::compute(&frame, Layout::default(), true, 1.0, true);
        assert_eq!(geom.right_ext, SINGLE_WING);
        let btn = geom.action_btn.expect("action button");
        assert!(btn[0] > WINDOW.0 * 0.5);
        assert!((geom.pill_rect[2] - (112.0 + SINGLE_WING)).abs() < 1e-4);
    }

    #[test]
    fn unhovered_hover_sensor_is_pill_plus_8pt_halo() {
        let frame = sample_frame();
        let geom = WingGeom::compute(&frame, Layout::default(), true, 0.0, false);
        assert!((geom.hover_sensor[0] - (geom.pill_rect[0] - HOVER_HALO)).abs() < 1e-4);
        assert!((geom.hover_sensor[1] - (geom.pill_rect[1] - HOVER_HALO)).abs() < 1e-4);
        assert!((geom.hover_sensor[2] - (geom.pill_rect[2] + 2.0 * HOVER_HALO)).abs() < 1e-4);
        assert!((geom.hover_sensor[3] - (geom.pill_rect[3] + 2.0 * HOVER_HALO)).abs() < 1e-4);
        assert!(geom.action_btn.is_none());
    }

    #[test]
    fn hover_state_arms_regions_while_recording_and_disarms_when_idle() {
        let mut state = HoverState::default();
        assert_eq!(state.input_mode, OverlayInput::None);
        assert!(!state.ui_visible());
        assert!(!state.zone_mounted());
        assert!(!state.step_spring(true, 1.0 / 120.0, false, None));
        assert_eq!(state.input_mode, OverlayInput::Regions);
        assert!(!state.animating());
        assert!(!state.step_spring(false, 1.0 / 120.0, false, None));
        assert_eq!(state.input_mode, OverlayInput::None);
        assert!(!state.animating());
    }
}
