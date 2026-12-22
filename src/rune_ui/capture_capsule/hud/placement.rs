//! Pure Shape-matched placement for the recording HUD, in display-local points.
//!
//! Both the setup card and the live bar share this geometry. No Rune, clock,
//! or I/O dependencies, so fixtures and tests exercise it on every platform.

use super::contract::HudDisplay;

/// Clears the 11 pt resize-handle hitbox overhang.
pub(super) const GAP: f32 = 16.0;
/// Inset inside the display's visible frame.
pub(super) const MARGIN: f32 = 12.0;
/// Height of the selection size hint.
pub(super) const HINT_H: f32 = 22.0;
/// Air between the setup panel and the size hint (or external dimension tag).
pub(super) const HINT_CLEARANCE: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Preference {
    /// Boxy card with a side menu: below, side, above, inside.
    Setup,
    /// Slim toolbar: below, above, side, inside.
    Bar,
}

/// The display's visible frame in display-local coordinates, clipped to the
/// display frame. Falls back to the full display frame when unusable.
pub(super) fn local_visible(display: HudDisplay) -> [f32; 4] {
    let [dx, dy, dw, dh] = display.frame;
    let bounds = [0.0, 0.0, dw.max(0.0), dh.max(0.0)];
    let [vx, vy, vw, vh] = display.visible_frame;
    if ![dx, dy, dw, dh, vx, vy, vw, vh]
        .iter()
        .all(|v| v.is_finite())
    {
        return bounds;
    }
    intersect([vx - dx, vy - dy, vw, vh], bounds).unwrap_or(bounds)
}

/// A global target frame in display-local coordinates, clipped to the display
/// frame. `None` when non-finite or empty after clipping.
pub(super) fn local_target(display: HudDisplay, frame: [f32; 4]) -> Option<[f32; 4]> {
    let [dx, dy, dw, dh] = display.frame;
    if ![dx, dy, dw, dh].iter().all(|v| v.is_finite()) || !frame.iter().all(|v| v.is_finite()) {
        return None;
    }
    intersect(
        [frame[0] - dx, frame[1] - dy, frame[2], frame[3]],
        [0.0, 0.0, dw, dh],
    )
}

/// Strict overlap of `a` with `b` expanded outward by `pad` on every side.
pub(super) fn overlaps_padded(a: [f32; 4], b: [f32; 4], pad: f32) -> bool {
    a[0] < b[0] + b[2] + pad
        && a[0] + a[2] > b[0] - pad
        && a[1] < b[1] + b[3] + pad
        && a[1] + a[3] > b[1] - pad
}

/// Places a HUD panel of `size` on `display`, returning display-local
/// `[x, y, width, height]`.
pub(super) fn anchor(
    display: HudDisplay,
    size: [f32; 2],
    target: Option<[f32; 4]>,
    top_tag: Option<[f32; 4]>,
    camera: Option<[f32; 4]>,
    pref: Preference,
) -> [f32; 4] {
    let visible = local_visible(display);
    let safe = inset(visible, MARGIN);
    let [sx, sy, sw, sh] = safe;
    let s_right = sx + sw;
    let s_bottom = sy + sh;
    let [pw, ph] = size;
    let top_tag = top_tag.filter(|t| t.iter().all(|v| v.is_finite()) && t[2] > 0.0 && t[3] > 0.0);

    if let Some([tx, ty, tw, th]) = target
        && [tx, ty, tw, th].iter().all(|v| v.is_finite())
        && tw > 0.0
        && th > 0.0
    {
        let cx = tx + tw * 0.5;
        let cy = ty + th * 0.5;

        let below_y = ty + th + GAP;
        let below = (below_y >= sy && below_y + ph <= s_bottom)
            .then(|| [clamp_axis(cx - pw * 0.5, pw, sx, sw), below_y, pw, ph]);

        let ceiling = top_tag.map_or(ty, |tag| ty.min(tag[1]));
        let above_y = ceiling - GAP - ph;
        let above = (above_y >= sy && above_y + ph <= s_bottom)
            .then(|| [clamp_axis(cx - pw * 0.5, pw, sx, sw), above_y, pw, ph]);

        let side_candidate = |x: f32, space: f32| -> ([f32; 4], bool, f32) {
            let mut rect = [x, clamp_axis(cy - ph * 0.5, ph, sy, sh), pw, ph];
            let mut clear = true;
            if let Some(tag) = top_tag
                && overlaps_padded(rect, tag, HINT_CLEARANCE)
            {
                let below_tag = tag[1] + tag[3] + HINT_CLEARANCE;
                if below_tag >= sy && below_tag + ph <= s_bottom {
                    rect[1] = below_tag;
                } else {
                    clear = false;
                }
            }
            (rect, clear, space)
        };
        let right_x = tx + tw + GAP;
        let right = (right_x >= sx && right_x + pw <= s_right)
            .then(|| side_candidate(right_x, s_right - right_x));
        let left_x = tx - GAP - pw;
        let left = (left_x >= sx && left_x + pw <= s_right)
            .then(|| side_candidate(left_x, (tx - GAP) - sx));
        let pick = |r: Option<([f32; 4], bool, f32)>, l: Option<([f32; 4], bool, f32)>| match (r, l)
        {
            (Some((rr, _, rs)), Some((lr, _, ls))) => Some(if rs >= ls { rr } else { lr }),
            (Some((rr, _, _)), None) => Some(rr),
            (None, Some((lr, _, _))) => Some(lr),
            (None, None) => None,
        };
        let clear_side = pick(right.filter(|c| c.1), left.filter(|c| c.1));
        let any_side = pick(right, left);

        let hit = match pref {
            Preference::Setup => below.or(clear_side).or(above).or(any_side),
            Preference::Bar => below.or(above).or(clear_side).or(any_side),
        };
        if let Some(rect) = hit {
            return rect;
        }
    }

    // Inside fallback: bottom-center of the boxed target (or the visible area).
    let [bx, by, bw, bh] = target
        .and_then(|t| intersect(t, visible))
        .unwrap_or(visible);
    let mut ix = clamp_axis(bx + (bw - pw) * 0.5, pw, sx, sw);
    let iy = clamp_axis(by + bh - ph - MARGIN, ph, sy, sh);
    if let Some(cam) = camera
        && overlaps_padded([ix, iy, pw, ph], cam, MARGIN)
    {
        let nudged = cam[0] + cam[2] + MARGIN;
        let max_right = (bx + bw - MARGIN).min(s_right);
        if nudged >= sx && nudged + pw <= max_right {
            ix = nudged;
        }
    }
    [ix, iy, pw, ph]
}

fn intersect(a: [f32; 4], b: [f32; 4]) -> Option<[f32; 4]> {
    if !a.iter().all(|v| v.is_finite()) || !b.iter().all(|v| v.is_finite()) {
        return None;
    }
    let x = a[0].max(b[0]);
    let y = a[1].max(b[1]);
    let right = (a[0] + a[2]).min(b[0] + b[2]);
    let bottom = (a[1] + a[3]).min(b[1] + b[3]);
    let width = right - x;
    let height = bottom - y;
    (width > 0.0 && height > 0.0).then_some([x, y, width, height])
}

fn inset(rect: [f32; 4], margin: f32) -> [f32; 4] {
    let ix = margin.min(rect[2] * 0.5);
    let iy = margin.min(rect[3] * 0.5);
    [
        rect[0] + ix,
        rect[1] + iy,
        rect[2] - ix * 2.0,
        rect[3] - iy * 2.0,
    ]
}

fn clamp_axis(val: f32, size: f32, min: f32, span: f32) -> f32 {
    if min + span - size < min {
        min + (span - size) * 0.5
    } else {
        val.clamp(min, min + span - size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(frame: [f32; 4]) -> HudDisplay {
        HudDisplay {
            id: 1,
            frame,
            visible_frame: frame,
            scale: 2.0,
            safe_top: 0.0,
        }
    }

    fn with_visible(frame: [f32; 4], visible_frame: [f32; 4]) -> HudDisplay {
        HudDisplay {
            visible_frame,
            ..display(frame)
        }
    }

    const CARD: [f32; 2] = [260.0, 196.0];
    const BAR: [f32; 2] = [346.0, 44.0];

    #[test]
    fn below_wins_when_there_is_room() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);
        let target = Some([300.0, 200.0, 300.0, 200.0]);
        let expected = [277.0, 416.0, 346.0, 44.0];
        assert_eq!(
            anchor(d, BAR, target, None, None, Preference::Bar),
            expected
        );
        assert_eq!(
            anchor(d, BAR, target, None, None, Preference::Setup),
            expected
        );
    }

    #[test]
    fn side_tie_breaks_to_the_right() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);
        let target = Some([370.0, 700.0, 260.0, 100.0]);
        // Below fails, above fits, but Setup prefers a side. Both sides have
        // 342 pt of room, so the tie goes right. Y clamps to the safe bottom.
        assert_eq!(
            anchor(d, CARD, target, None, None, Preference::Setup),
            [646.0, 592.0, 260.0, 196.0]
        );
    }

    #[test]
    fn side_picks_the_roomier_left() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);
        let target = Some([500.0, 700.0, 160.0, 100.0]);
        assert_eq!(
            anchor(d, CARD, target, None, None, Preference::Setup),
            [224.0, 592.0, 260.0, 196.0]
        );
    }

    #[test]
    fn setup_and_bar_diverge_at_bottom_left_and_center() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);

        let left = Some([12.0, 700.0, 100.0, 100.0]);
        assert_eq!(
            anchor(d, CARD, left, None, None, Preference::Setup),
            [128.0, 592.0, 260.0, 196.0]
        );
        assert_eq!(
            anchor(d, CARD, left, None, None, Preference::Bar),
            [12.0, 488.0, 260.0, 196.0]
        );

        let center = Some([370.0, 700.0, 260.0, 100.0]);
        assert_eq!(
            anchor(d, CARD, center, None, None, Preference::Setup),
            [646.0, 592.0, 260.0, 196.0]
        );
        assert_eq!(
            anchor(d, CARD, center, None, None, Preference::Bar),
            [370.0, 488.0, 260.0, 196.0]
        );
    }

    #[test]
    fn wide_bottom_goes_above() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);
        let target = Some([50.0, 650.0, 800.0, 100.0]);
        let expected = [320.0, 438.0, 260.0, 196.0];
        assert_eq!(
            anchor(d, CARD, target, None, None, Preference::Setup),
            expected
        );
        assert_eq!(
            anchor(d, CARD, target, None, None, Preference::Bar),
            expected
        );
    }

    #[test]
    fn above_clears_an_external_tag() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);
        let target = Some([50.0, 400.0, 800.0, 200.0]);
        assert_eq!(
            anchor(d, CARD, target, None, None, Preference::Setup),
            [320.0, 188.0, 260.0, 196.0]
        );
        let tag = Some([60.0, 362.0, 170.0, 28.0]);
        assert_eq!(
            anchor(d, CARD, target, tag, None, Preference::Setup),
            [320.0, 150.0, 260.0, 196.0]
        );
        // A tag strictly below the target top does not lower the panel.
        let inside_tag = Some([60.0, 410.0, 170.0, 28.0]);
        assert_eq!(
            anchor(d, CARD, target, inside_tag, None, Preference::Setup),
            [320.0, 188.0, 260.0, 196.0]
        );
    }

    #[test]
    fn external_tag_blocking_above_falls_back_inside() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);
        let target = Some([50.0, 400.0, 800.0, 200.0]);
        let high_tag = Some([60.0, 200.0, 170.0, 28.0]);
        assert_eq!(
            anchor(d, CARD, target, high_tag, None, Preference::Setup),
            [320.0, 392.0, 260.0, 196.0]
        );
        assert_eq!(
            anchor(d, CARD, target, high_tag, None, Preference::Bar),
            [320.0, 392.0, 260.0, 196.0]
        );
    }

    #[test]
    fn side_avoids_overlapping_an_external_tag() {
        let d = display([0.0, 0.0, 960.0, 700.0]);
        // Narrow bottom-center box: right side overlaps the overhanging tag,
        // and cannot shift below it inside safe bottom (688), so pick left.
        let centered = Some([400.0, 500.0, 100.0, 100.0]);
        let tag = [410.0, 462.0, 170.0, 28.0];
        assert_eq!(
            anchor(d, CARD, centered, Some(tag), None, Preference::Setup),
            [124.0, 452.0, 260.0, 196.0]
        );

        // Near left edge with room below the tag: keep right side, shift Y down.
        let shifted = Some([20.0, 490.0, 100.0, 100.0]);
        let shifted_tag = [30.0, 452.0, 170.0, 28.0];
        assert_eq!(
            anchor(d, CARD, shifted, Some(shifted_tag), None, Preference::Setup),
            [136.0, 488.0, 260.0, 196.0]
        );

        // Near left edge with no room below the tag: fall back to above the tag.
        let pinned = Some([20.0, 500.0, 100.0, 100.0]);
        let pinned_tag = [30.0, 462.0, 170.0, 28.0];
        assert_eq!(
            anchor(d, CARD, pinned, Some(pinned_tag), None, Preference::Setup),
            [12.0, 250.0, 260.0, 196.0]
        );
    }

    #[test]
    fn local_target_clips_and_rejects_bad_frames() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);
        assert_eq!(
            local_target(d, [-50.0, 700.0, 200.0, 150.0]),
            Some([0.0, 700.0, 150.0, 100.0])
        );
        assert_eq!(
            local_target(d, [900.0, -40.0, 200.0, 100.0]),
            Some([900.0, 0.0, 100.0, 60.0])
        );
        assert_eq!(local_target(d, [0.0, 0.0, 0.0, 500.0]), None);
        assert_eq!(local_target(d, [1200.0, 100.0, 100.0, 100.0]), None);
        assert_eq!(local_target(d, [f32::NAN, 0.0, 100.0, 100.0]), None);
        assert_eq!(local_target(d, [0.0, 0.0, 100.0, f32::INFINITY]), None);
    }

    #[test]
    fn anchor_uses_the_clipped_partially_offscreen_target() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);
        let target = local_target(d, [250.0, 700.0, 300.0, 300.0]);
        assert_eq!(target, Some([250.0, 700.0, 300.0, 100.0]));
        assert_eq!(
            anchor(d, BAR, target, None, None, Preference::Bar),
            [227.0, 640.0, 346.0, 44.0]
        );
    }

    #[test]
    fn negative_origin_display_is_converted_to_local() {
        let d = display([-1280.0, -200.0, 1280.0, 800.0]);
        assert_eq!(local_visible(d), [0.0, 0.0, 1280.0, 800.0]);
        let target = local_target(d, [-1200.0, -150.0, 400.0, 300.0]);
        assert_eq!(target, Some([80.0, 50.0, 400.0, 300.0]));
        let rect = anchor(d, CARD, target, None, None, Preference::Setup);
        assert_eq!(rect, [150.0, 366.0, 260.0, 196.0]);
        assert!(rect.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn visible_frame_clamps_menu_bar_and_dock_insets() {
        let d = with_visible([0.0, 0.0, 1440.0, 900.0], [0.0, 25.0, 1440.0, 800.0]);
        assert_eq!(local_visible(d), [0.0, 25.0, 1440.0, 800.0]);

        // A target matching the whole visible frame forces the inside fallback.
        let target = Some([0.0, 25.0, 1440.0, 800.0]);
        let rect = anchor(d, BAR, target, None, None, Preference::Bar);
        // Bottom sits 12 pt above the Dock edge at 25 + 800 = 825.
        assert_eq!(rect, [547.0, 769.0, 346.0, 44.0]);
        assert_eq!(rect[1] + rect[3], 813.0);
    }

    #[test]
    fn visible_frame_outside_a_shrunk_display_frame_falls_back() {
        let wider = with_visible([100.0, 100.0, 800.0, 600.0], [0.0, 0.0, 1440.0, 900.0]);
        assert_eq!(local_visible(wider), [0.0, 0.0, 800.0, 600.0]);

        let disjoint = with_visible([100.0, 100.0, 800.0, 600.0], [2000.0, 2000.0, 100.0, 100.0]);
        assert_eq!(local_visible(disjoint), [0.0, 0.0, 800.0, 600.0]);

        let bad = with_visible([100.0, 100.0, 800.0, 600.0], [f32::NAN, 0.0, 100.0, 100.0]);
        assert_eq!(local_visible(bad), [0.0, 0.0, 800.0, 600.0]);

        let negative = display([0.0, 0.0, -10.0, 40.0]);
        assert_eq!(local_visible(negative), [0.0, 0.0, 0.0, 40.0]);
    }

    #[test]
    fn empty_missing_and_non_finite_targets_use_inside_fallback() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);
        let expected = [370.0, 592.0, 260.0, 196.0];
        for target in [
            None,
            Some([0.0, 0.0, 0.0, 0.0]),
            Some([300.0, 300.0, -20.0, 100.0]),
            Some([f32::NAN, 300.0, 100.0, 100.0]),
            Some([300.0, f32::INFINITY, 100.0, 100.0]),
        ] {
            assert_eq!(
                anchor(d, CARD, target, None, None, Preference::Setup),
                expected,
                "target={target:?}"
            );
        }
    }

    #[test]
    fn camera_nudge_moves_inside_panel_when_it_fits() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);
        let cam = Some([370.0, 600.0, 100.0, 100.0]);
        assert_eq!(
            anchor(d, CARD, None, None, cam, Preference::Setup),
            [482.0, 592.0, 260.0, 196.0]
        );
    }

    #[test]
    fn camera_nudge_stays_put_when_it_does_not_fit() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);
        let cam = Some([600.0, 600.0, 200.0, 100.0]);
        assert_eq!(
            anchor(d, CARD, None, None, cam, Preference::Setup),
            [370.0, 592.0, 260.0, 196.0]
        );
    }

    #[test]
    fn camera_nudge_respects_the_target_box_right_edge() {
        let d = display([0.0, 0.0, 1000.0, 800.0]);
        let target = Some([200.0, 30.0, 600.0, 770.0]);
        // Target box ends at 800, so the nudge limit is 800 - 12 = 788.
        assert_eq!(
            anchor(
                d,
                CARD,
                target,
                None,
                Some([370.0, 600.0, 100.0, 100.0]),
                Preference::Setup
            ),
            [482.0, 592.0, 260.0, 196.0]
        );
        assert_eq!(
            anchor(
                d,
                CARD,
                target,
                None,
                Some([500.0, 600.0, 100.0, 100.0]),
                Preference::Setup
            ),
            [370.0, 592.0, 260.0, 196.0]
        );
    }

    #[test]
    fn tiny_display_centers_panels_with_capped_margins() {
        let d = display([0.0, 0.0, 200.0, 100.0]);
        // Safe area is [12, 12, 176, 76]; both spans are narrower than CARD.
        assert_eq!(
            anchor(d, CARD, None, None, None, Preference::Setup),
            [-30.0, -48.0, 260.0, 196.0]
        );

        let tiny = display([0.0, 0.0, 10.0, 10.0]);
        // Margin caps at half the span: [5, 5, 0, 0].
        assert_eq!(
            anchor(tiny, CARD, None, None, None, Preference::Setup),
            [-125.0, -93.0, 260.0, 196.0]
        );
    }

    #[test]
    fn overlaps_padded_uses_strict_expanded_overlap() {
        let a = [0.0, 0.0, 10.0, 10.0];
        let right = [10.0, 0.0, 10.0, 10.0];
        assert!(!overlaps_padded(a, right, 0.0));
        assert!(overlaps_padded(a, right, 1.0));

        let below = [0.0, 10.0, 10.0, 10.0];
        assert!(!overlaps_padded(a, below, 0.0));
        assert!(overlaps_padded(a, below, 1.0));

        let corner = [10.0, 10.0, 5.0, 5.0];
        assert!(!overlaps_padded(a, corner, 0.0));
        assert!(overlaps_padded(a, corner, 1.0));

        let overlapping = [5.0, 5.0, 10.0, 10.0];
        assert!(overlaps_padded(a, overlapping, 0.0));
        assert!(overlaps_padded(a, a, 0.0));

        let far = [100.0, 100.0, 10.0, 10.0];
        assert!(!overlaps_padded(a, far, MARGIN));
    }
}
