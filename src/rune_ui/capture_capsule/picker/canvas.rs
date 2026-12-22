//! Shared picker canvas rendering for Classic and Unified looks: the root
//! view, dim cutout and target outline, floating badge pill, camera cursor,
//! and fixture desktop backdrop.

use rune::{Cursor, Cx, El, Live, Transition, el, row, text};

use super::super::flow::Mode;
use super::{
    AREA_EDGE, AREA_RING, BADGE_PX, BADGE_TEXT, Badge, CAMERA, DIM, FADE, Kind, MOVE, PickerState,
    TINT, WINDOW_RADIUS, WINDOW_RING, Window, unified,
};
use crate::rune_ui::controls::Paint;

pub(crate) fn view(s: &PickerState, cx: &mut Cx<PickerState>) -> El {
    let p = Paint::new(cx.system_dark(), cx.env().scale);
    let scene = &s.scene;
    let [w, h] = scene.size;
    let mode = s.aim.as_ref().map(|aim| aim.mode);
    let cursor = match &s.unified {
        Some(bar) => {
            if s.bar_visible() && (bar.over || s.unified_menu_open() || s.options_open()) {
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
    if let Some(frozen) = s.frozen_display() {
        root = root.child(frozen.el([w, h]));
    } else if s.backdrop {
        root = root.child(desktop(p, s));
    }
    let reduced = cx.is_reduced_motion();
    let look = s.look();
    let mut layer = el()
        .key("layer")
        .trace_name("picker")
        .absolute(0.0, 0.0)
        .size(w, h)
        .clip_soft(0.0)
        .opacity(if scene.on { 1.0 } else { 0.0 })
        .opacity_motion(FADE)
        .motion(if s.unified.is_some() {
            unified::MOVE
        } else {
            MOVE
        });
    if look == unified::Look::Unified
        && scene.kind == Kind::Area
        && scene.target[2] > 0.0
        && scene.target[3] > 0.0
    {
        layer = layer.child(unified::area_shadow(p, scene.target));
    }
    layer = layer.child(dim(p, scene.kind, scene.target, true, look, [w, h]));
    if let Some(bar) = &s.unified {
        let gp = super::super::glass::paint(cx.system_dark(), cx.env().scale);
        return unified::finish_view(root, layer, p, gp, s, bar, reduced);
    }
    root = root.child(layer.child(badge_pill(p, &s.badge, &s.badge_alpha, reduced, look)));
    // Beside the layer rather than in it, as the pointer it stands in for.
    if mode == Some(Mode::Window) {
        root = root.child(
            camera(p)
                .live_offset(&s.camera)
                .opacity(if scene.on { 1.0 } else { 0.0 })
                .opacity_motion(FADE),
        );
    }
    root
}

/// Shared badge pill builder for Classic and Unified picker looks.
pub(in crate::rune_ui::capture_capsule) fn badge_pill(
    p: Paint,
    badge: &Badge,
    alpha: &Live<f32>,
    reduced: bool,
    look: unified::Look,
) -> El {
    let k = p.k;
    let [bx, by, bw, bh] = badge.rect;
    let (radius, px, style) = match look {
        unified::Look::Classic => (bh * 0.5, BADGE_PX, BADGE_TEXT),
        unified::Look::Unified if badge.key == "size" => (
            k.radius.sm,
            unified::READOUT_PX,
            p.tabular(k.ty.small_medium),
        ),
        unified::Look::Unified => (bh * 0.5, BADGE_PX, p.strong()),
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
    if look == unified::Look::Unified && super::super::glass::on() {
        pill = super::super::glass::shell(pill, super::super::glass::Lift::Pill);
    } else {
        let border = if look == unified::Look::Unified {
            k.c.border_weak
        } else {
            k.c.border_base
        };
        pill = pill.fill(k.c.bg_base).border(p.hair, border);
        for shadow in &k.elevation.floating {
            pill = pill.box_shadow(*shadow);
        }
    }
    let text_w = (bw - 2.0 * px).max(0.0);
    pill.child(
        el().key("badge-clip")
            .absolute(0.0, 0.0)
            .size(bw, bh)
            .clip_rounded(radius)
            .child(
                el().key(format!("text:{}", badge.key))
                    .absolute(px, 0.0)
                    .size(text_w, bh)
                    .child(
                        row()
                            .center()
                            .size(text_w, bh)
                            .child(text(&badge.text).font(style).color(p.text())),
                    )
                    .transition(swap),
            ),
    )
}

pub(in crate::rune_ui::capture_capsule) struct DimStyle {
    pub(in crate::rune_ui::capture_capsule) veil: f32,
    pub(in crate::rune_ui::capture_capsule) radius: f32,
    pub(in crate::rune_ui::capture_capsule) ring: f32,
    pub(in crate::rune_ui::capture_capsule) ring_color: rune::Color,
    pub(in crate::rune_ui::capture_capsule) edge: f32,
    pub(in crate::rune_ui::capture_capsule) edge_radius: f32,
    pub(in crate::rune_ui::capture_capsule) edge_color: rune::Color,
    pub(in crate::rune_ui::capture_capsule) tint: rune::Color,
}

/// The dim around `target` (`[x, y, w, h]` in the overlay's points) and
/// the outline `kind` gives it: one border reaching past every edge of the
/// display `screen`, so it moves with the target in one piece. A window is
/// tinted only while `tinted`, as the picker aims; the recording dim
/// ([`super::super::recording_dim`]) draws the same hole and outline untinted.
pub(in crate::rune_ui::capture_capsule) fn dim(
    p: Paint,
    kind: Kind,
    [x, y, tw, th]: [f32; 4],
    tinted: bool,
    look: unified::Look,
    screen: [f32; 2],
) -> El {
    let k = p.k;
    let style = match look {
        unified::Look::Unified => unified::dim_style(p, kind, tw, th, tinted),
        unified::Look::Classic => {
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
            DimStyle {
                veil: DIM,
                radius,
                ring,
                ring_color,
                edge: AREA_RING,
                edge_radius: radius + AREA_RING,
                edge_color,
                tint,
            }
        }
    };
    let reach = dim_reach([x, y, tw, th], screen, style.radius);
    let mut target = el()
        .key("target")
        .trace_name("target")
        .absolute(reach, reach)
        .size(tw, th)
        .radius(style.radius)
        .fill(style.tint)
        .child(
            el().trace_name("edge")
                .absolute(-style.edge, -style.edge)
                .size(tw + 2.0 * style.edge, th + 2.0 * style.edge)
                .radius(style.edge_radius)
                .border(style.edge, style.edge_color)
                .child(
                    el().trace_name("ring")
                        .absolute(style.edge, style.edge)
                        .size(tw, th)
                        .radius(style.radius)
                        .border(style.ring, style.ring_color),
                ),
        );
    if look == unified::Look::Unified
        && kind == Kind::Area
        && tw >= unified::TICK_MIN_SIDE
        && th >= unified::TICK_MIN_SIDE
    {
        target = unified::add_ticks(target, p, tw, th);
    }
    let mut dim = el()
        .key("dim")
        .trace_name("dim")
        .absolute(x - reach, y - reach)
        .size(tw + 2.0 * reach, th + 2.0 * reach)
        .radius(style.radius + reach);
    if style.veil > 0.0 {
        dim = dim.border(reach, k.alpha(k.c.black, style.veil));
    }
    dim.child(target)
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
pub(in crate::rune_ui::capture_capsule) fn desk(
    p: Paint,
    display: [f32; 4],
    windows: &[Window],
) -> El {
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

/// Border width that keeps every corner of `screen` inside the rounded dim
/// (`radius + reach`) around `target`. Floored at `screen`'s diagonal so every
/// on-screen drag or window-to-window spring uses one constant width instead of
/// snapping `border(reach)` mid-flight; off-screen multi-monitor targets widen
/// `reach` automatically.
fn dim_reach([x, y, tw, th]: [f32; 4], [sw, sh]: [f32; 2], radius: f32) -> f32 {
    let r = radius
        .max(0.0)
        .min(tw.max(0.0) * 0.5)
        .min(th.max(0.0) * 0.5);
    let lx = (x + r).max(0.0);
    let rx = (sw - (x + tw - r)).max(0.0);
    let ty = (y + r).max(0.0);
    let by = (sh - (y + th - r)).max(0.0);
    let corners = lx.max(rx).hypot(ty.max(by));
    (corners - r).max(sw.hypot(sh)).ceil().max(1.0) + 1.0
}

#[cfg(test)]
mod tests {
    use super::dim_reach;

    fn inside_rounded_rect([px, py]: [f32; 2], [rx, ry, rw, rh]: [f32; 4], r: f32) -> bool {
        let hx = rw * 0.5;
        let hy = rh * 0.5;
        let r = r.min(hx).min(hy);
        let qx = (px - (rx + hx)).abs() - (hx - r);
        let qy = (py - (ry + hy)).abs() - (hy - r);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) <= r
    }

    #[test]
    fn dim_reach_covers_all_four_screen_corners_and_stays_constant_on_screen() {
        let cases = [
            ([2560.0, 1440.0], [0.0, 0.0, 200.0, 200.0], 0.0),
            ([2560.0, 1440.0], [2360.0, 1240.0, 200.0, 200.0], 0.0),
            ([1440.0, 900.0], [0.0, 0.0, 100.0, 100.0], 10.0),
            ([1440.0, 900.0], [0.0, 0.0, 0.0, 0.0], 0.0),
            // Multi-monitor: target completely off-screen in every direction.
            ([1440.0, 900.0], [3500.0, 0.0, 200.0, 200.0], 0.0),
            ([1440.0, 900.0], [-2000.0, 400.0, 200.0, 200.0], 0.0),
            ([1440.0, 900.0], [500.0, -1500.0, 200.0, 200.0], 0.0),
            ([1440.0, 900.0], [500.0, 2500.0, 200.0, 200.0], 10.0),
        ];
        for (screen, target, radius) in cases {
            let [x, y, tw, th] = target;
            let reach = dim_reach(target, screen, radius);
            let outer = [x - reach, y - reach, tw + 2.0 * reach, th + 2.0 * reach];
            let outer_r = radius + reach;
            for corner in [
                [0.0, 0.0],
                [screen[0], 0.0],
                [0.0, screen[1]],
                [screen[0], screen[1]],
            ] {
                assert!(
                    inside_rounded_rect(corner, outer, outer_r),
                    "corner {corner:?} outside dim for screen={screen:?} target={target:?} reach={reach}"
                );
            }
        }
        // Any on-screen target keeps the exact same reach during springs/drags.
        let screen = [2560.0, 1440.0];
        let a = dim_reach([0.0, 0.0, 200.0, 200.0], screen, 0.0);
        let b = dim_reach([1200.0, 600.0, 200.0, 200.0], screen, 10.0);
        let c = dim_reach([2560.0, 1440.0, 0.0, 0.0], screen, 0.0);
        assert_eq!(a, b);
        assert_eq!(b, c);
        assert!(a < 3000.0);
    }
}
