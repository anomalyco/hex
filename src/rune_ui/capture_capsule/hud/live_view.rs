//! The control strip is a single scaled unit in display-local points. Only
//! the contents of the middle slot change when discard is armed.
use super::contract::{HudPhase, HudSnapshot};
use super::icons;
use super::live::{self, ACTIONS, CELL, Control, EDGE, GRIP, LiveHost, LiveState, TIMER, WIDTH};
use crate::desktop::i18n::tr;
use crate::rune_ui::capture_capsule::surface;
use crate::rune_ui::controls::{CAPSULE, METRICS, Paint};
use rune::{Align, Anim, Cursor, Drag, El, Phase, Side, Tx, el, icon, row, text};

const BAR: &str = "hud-live";
const RING: f32 = 19.0;
const STOP: f32 = 7.0;
const STROKE: f32 = 1.5;
const TIMER_GAP: f32 = 8.0;
const DOT_PITCH: f32 = 5.0;
const DOT: f32 = 2.0;
const DIVIDER: f32 = 1.0;
const PROCESSING: &str = "hud-processing";
const PROCESSING_PX: f32 = 16.0;
const PROCESSING_SPIN: f32 = 18.0;
const PROCESSING_GAP: f32 = 8.0;
const SPIN_RADIUS: f32 = 6.2;
const SPIN_DOT: f32 = 2.7;
const SHIMMER_SECONDS: f32 = 1.8;
const SHIMMER_WIDTH: f32 = 0.14;

/// Add to a display-sized root, after selection/ink. Only the controls take
/// pointer input. `LiveState::placement().bounds()` is the native hit rect.
pub(crate) fn view<H: LiveHost>(p: Paint, s: &HudSnapshot, local: &LiveState) -> El {
    match s.phase {
        HudPhase::Setup => el(),
        HudPhase::Recording => recording::<H>(p, s, local),
        HudPhase::Processing => processing(p, s, local),
    }
}

fn recording<H: LiveHost>(p: Paint, s: &HudSnapshot, local: &LiveState) -> El {
    let place = local.placement(s);
    let [x, y, w, h] = place.bounds();
    let mut panel = el()
        .key(BAR)
        .absolute(0.0, 0.0)
        .size(WIDTH, CELL)
        .origin(0.0, 0.0)
        .scale(place.scale)
        .role("group")
        .label(tr("Screen recording"))
        .fill(p.k.c.bg_base)
        .radius(CAPSULE.radius)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .on_hover_change(|host: &mut H, inside, _| host.live_state().hovered = inside);
    for shadow in &p.k.elevation.overlay {
        panel = panel.box_shadow(*shadow);
    }
    let (opacity, offset) = local.motion.unwrap_or((1.0, 0.0));
    let middle = if s.confirming_discard {
        decision::<H>(p, s)
    } else {
        tools::<H>(p, s)
    };
    // Only clip the cells' fills. The scaled shell paints the outer shadow.
    let cells = row()
        .size(WIDTH, CELL)
        .clip_rounded(CAPSULE.radius)
        .child(timer::<H>(p, s, local))
        .child(
            middle
                .size(ACTIONS, CELL)
                .opacity(opacity)
                .offset(0.0, offset),
        )
        .child(grip::<H>(p, s, place.origin))
        .child(
            el().absolute(0.0, 0.0)
                .size(WIDTH, CELL)
                .radius(CAPSULE.radius)
                .border(p.hair, p.k.c.border_base),
        );
    let mut root = el().absolute(x, y).size(w, h).child(panel.child(cells));
    let mut status_gap = 8.0;
    if !s.confirming_discard
        && let Some(key) = local.tooltip.visible()
        && let Some(owner) = Control::TOOLS
            .into_iter()
            .chain([Control::Finish, Control::Grip])
            .find(|control| control.key() == key)
        && let Some(tip) = local.tooltip.view(p, owner.title(s), None)
    {
        root = root.child(tip);
        status_gap += super::tooltip::CLEARANCE;
    }
    if let Some(status) = &s.status {
        let message = tr(status.message_key);
        root = root.child(
            row()
                .key("hud-live-status")
                .anchored_fit(BAR, Side::Top, Align::Center, status_gap)
                .anchored_unscaled()
                .anchored_margin(4.0)
                .role("status")
                .label(message)
                .max_w(w)
                .px(12.0)
                .py(8.0)
                .radius(p.k.radius.lg)
                .fill(p.k.c.bg_base)
                .border(p.hair, p.k.c.border_weak)
                .child(
                    text(message)
                        .font(p.description())
                        .color(p.k.c.danger.fg)
                        .a11y_hidden(),
                ),
        );
    }
    root
}

fn processing_glyphs(label: &str, style: rune::TextStyle) -> Vec<(char, f32, f32)> {
    let mut out = Vec::new();
    for (at, glyph) in label.char_indices() {
        let end = at + glyph.len_utf8();
        let x = if at == 0 {
            0.0
        } else {
            surface::measure(&label[..at], style)
        };
        out.push((glyph, x, surface::measure(&label[..end], style) - x));
    }
    out
}

/// The compact centered pill shown after Stop while the take finalizes and
/// delivers. Its placement is centered on the live bar's midpoint, same Y.
fn processing(p: Paint, s: &HudSnapshot, local: &LiveState) -> El {
    let label = tr("Processing…");
    let style = p.label();
    let text_width = surface::measure(label, style).max(1.0);
    let width = PROCESSING_PX * 2.0 + PROCESSING_SPIN + PROCESSING_GAP + text_width;
    let place = local.placement(s);
    let [bar_x, bar_y, bar_w, _] = place.bounds();
    let [_, _, display_w, display_h] = s.selection.display.frame;
    let x = (bar_x + bar_w * 0.5 - width * 0.5).clamp(EDGE, (display_w - width - EDGE).max(EDGE));
    let y = bar_y.clamp(EDGE, (display_h - CELL - EDGE).max(EDGE));
    let mut pill = el()
        .key(PROCESSING)
        .absolute(x, y)
        .size(width, CELL)
        .role("status")
        .label(label)
        .fill(p.k.c.bg_base)
        .radius(CAPSULE.radius);
    for shadow in &p.k.elevation.overlay {
        pill = pill.box_shadow(*shadow);
    }
    let time = local.processing_seconds();
    let mut spinner = el()
        .absolute(PROCESSING_PX, (CELL - PROCESSING_SPIN) * 0.5)
        .size(PROCESSING_SPIN, PROCESSING_SPIN)
        .a11y_hidden();
    let head = (time * 8.0).rem_euclid(8.0);
    for k in 0..8 {
        let angle = k as f32 * std::f32::consts::FRAC_PI_4 - std::f32::consts::FRAC_PI_2;
        let cx = PROCESSING_SPIN * 0.5 + SPIN_RADIUS * angle.cos();
        let cy = PROCESSING_SPIN * 0.5 + SPIN_RADIUS * angle.sin();
        let phase = (head - k as f32).rem_euclid(8.0);
        let opacity = (1.0 - phase / 7.5).clamp(0.18, 1.0);
        spinner = spinner.child(
            el().absolute(cx - SPIN_DOT * 0.5, cy - SPIN_DOT * 0.5)
                .size(SPIN_DOT, SPIN_DOT)
                .radius(SPIN_DOT * 0.5)
                .fill(p.text())
                .opacity(opacity),
        );
    }
    pill = pill.child(spinner);
    let reduced = local.reduced();
    let sweep = (time / SHIMMER_SECONDS).fract();
    let centre = -0.3 + 1.6 * (0.5 - 0.5 * (std::f32::consts::PI * sweep).cos());
    let mut glyphs = el()
        .absolute(PROCESSING_PX + PROCESSING_SPIN + PROCESSING_GAP, 0.0)
        .size(text_width, CELL)
        .a11y_hidden();
    for (glyph, gx, gw) in processing_glyphs(label, style) {
        let at = (gx + gw * 0.5) / text_width;
        let d = (at - centre) / SHIMMER_WIDTH;
        let opacity = if reduced {
            1.0
        } else {
            0.62 + 0.38 * (-d * d).exp()
        };
        glyphs = glyphs.child(
            row()
                .center_y()
                .absolute(gx, 0.0)
                .h(CELL)
                .w(gw)
                .opacity(opacity)
                .child(text(glyph).font(style).color(p.text())),
        );
    }
    pill.child(glyphs).child(
        el().absolute(0.0, 0.0)
            .size(width, CELL)
            .radius(CAPSULE.radius)
            .border(p.hair, p.k.c.border_base)
            .a11y_hidden(),
    )
}

fn button<H: LiveHost>(p: Paint, s: &HudSnapshot, control: Control, width: f32) -> El {
    let confirming = s.confirming_discard;
    let name = if control == Control::Grip {
        tr("Move recording controls")
    } else {
        control.title(s)
    };
    let mut target = row()
        .key(control.key())
        .role("button")
        .label(name)
        .size(width, CELL)
        .center()
        .hit();
    if control != Control::Finish {
        target = target.child(
            el().absolute(0.0, 0.0)
                .size(DIVIDER, CELL)
                .fill(p.k.c.border_muted),
        );
    }
    if control == Control::Camera {
        if !s.devices.camera_available {
            return target.disabled(true).focusable(false);
        }
        target = target.busy(live::camera_pending(s));
    }
    target = target
        .focusable(true)
        .focus_ring(2.0, -4.0, p.k.c.border_focus)
        .hover_fill(p.k.c.layer_01)
        .on_hover_change(move |host: &mut H, inside, tx| {
            let local = host.live_state();
            if !confirming && local.grab.is_none() {
                local.tooltip.hover(control.key(), inside, tx);
            }
        })
        .on_focus_change(move |host: &mut H, on, tx| {
            host.live_state().focus(control, on, tx.focus_visible());
        })
        .on_pressing_change(|host: &mut H, down, _| {
            if down {
                host.live_state().tooltip.hide();
            }
        });
    if control == Control::Grip {
        return target;
    }
    if let Some(active) = control.active(s) {
        target = target.checked(active);
        if active {
            target = target
                .fill(p.k.c.pressed)
                .hover_fill(p.k.c.bg_base.mix(p.k.c.text_base, 0.17));
        }
    }
    if let Some(action) = control.action(s) {
        target.on_press(move |host: &mut H, tx: &mut Tx| live::activate(host, action.clone(), tx))
    } else {
        target.disabled(true)
    }
}

fn timer<H: LiveHost>(p: Paint, s: &HudSnapshot, local: &LiveState) -> El {
    let danger = p.k.c.danger.fg;
    let elapsed = local.timer();
    button::<H>(p, s, Control::Finish, TIMER)
        .gap(TIMER_GAP)
        .label(format!("{}, {elapsed}", Control::Finish.title(s)))
        .child(
            row()
                .size(RING, RING)
                .radius(RING * 0.5)
                .border(STROKE, danger)
                .center()
                .child(el().size(STOP, STOP).radius(STROKE).fill(danger)),
        )
        .child(text(elapsed).font(p.clock()).color(danger).a11y_hidden())
}

fn tools<H: LiveHost>(p: Paint, s: &HudSnapshot) -> El {
    let glyphs = [
        &icons::MIC,
        &icons::SYSTEM_AUDIO,
        if s.devices.camera_available {
            &icons::CAMERA
        } else {
            &icons::CAMERA_UNAVAILABLE
        },
        &icons::DRAW,
        &icons::DISCARD,
    ];
    let mut tools = row().key("hud-live-tools");
    for (control, glyph) in Control::TOOLS.into_iter().zip(glyphs) {
        let active = control.active(s);
        let color = if active == Some(true) {
            p.k.c.text_base
        } else {
            p.k.c.icon_muted
        };
        let opacity = if control == Control::Camera && !s.devices.camera_available {
            0.68
        } else if active == Some(false) && control != Control::Draw {
            0.78
        } else {
            1.0
        };
        tools = tools.child(
            button::<H>(p, s, control, CELL).child(
                icon(glyph, METRICS.icon)
                    .color(color)
                    .opacity(opacity)
                    .a11y_hidden(),
            ),
        );
    }
    tools
}

fn decision<H: LiveHost>(p: Paint, s: &HudSnapshot) -> El {
    let discard = Control::Discard.title(s);
    let keep = Control::Keep.title(s);
    let style = p.strong();
    // The prototype's flex:auto shares spare space equally after measuring
    // the localized labels. Leave each choice room for two lines.
    let split = ((ACTIONS + surface::measure(discard, style) - surface::measure(keep, style))
        * 0.5)
        .clamp(CELL, ACTIONS - CELL);
    let danger = p.k.c.danger.fg;
    let label = |name: &'static str, color| {
        text(name)
            .font(style)
            .color(color)
            .max_lines(2)
            .a11y_hidden()
    };
    row()
        .key("hud-live-decision")
        .child(
            button::<H>(p, s, Control::Discard, split)
                .px(4.0)
                .fill(danger.alpha(0.06))
                .hover_fill(danger.alpha(0.13))
                .child(label(discard, danger)),
        )
        .child(
            button::<H>(p, s, Control::Keep, ACTIONS - split)
                .px(4.0)
                .child(label(keep, p.k.c.text_base)),
        )
}

fn grip<H: LiveHost>(p: Paint, s: &HudSnapshot, origin: [f32; 2]) -> El {
    let display = s.selection.display;
    let mut dots = el().size(10.0, 16.0).opacity(0.62);
    for i in 0..6 {
        let x = (i % 2) as f32 * DOT_PITCH;
        let y = (i / 2) as f32 * DOT_PITCH;
        let inset = (DOT_PITCH - DOT) * 0.5;
        dots = dots.child(
            el().absolute(x + inset, y + inset)
                .size(DOT, DOT)
                .radius(DOT * 0.5)
                .fill(p.k.c.icon_muted),
        );
    }
    button::<H>(p, s, Control::Grip, GRIP)
        .cursor(Cursor::Grab)
        .child(dots)
        .on_key(move |host: &mut H, event, tx| {
            let Some(action) = host.live_state().arrow(display, origin, &event.key) else {
                return false;
            };
            tx.instant();
            host.send(action, tx);
            true
        })
        .on_drag(move |host: &mut H, drag: &mut Drag, tx: &mut Tx| {
            let local = host.live_state();
            local.tooltip.hide();
            match drag.phase {
                Phase::Down => local.grab = Some(origin),
                Phase::Move | Phase::Up => {
                    let Some([x, y]) = local.grab else {
                        return;
                    };
                    if drag.phase == Phase::Up {
                        local.grab = None;
                    }
                    if !drag.cancelled() {
                        tx.instant();
                        let action = local.move_to(display, [x + drag.dx, y + drag.dy]);
                        host.send(action, tx);
                    }
                }
            }
        })
}
