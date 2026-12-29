// Headless unit tests for recording HUD placement (rec_hud_placement.h, Hex #4318).
// No window opens, no display wakes, no focus is stolen, and no audio plays.
#include <assert.h>
#include <math.h>
#include <stdio.h>
#include "rec_hud_placement.h"

static bool eq_f(CGFloat a, CGFloat b) {
    return fabs(a - b) < 1e-6;
}

static bool eq_r(CGRect a, CGRect b) {
    return eq_f(a.origin.x, b.origin.x)
        && eq_f(a.origin.y, b.origin.y)
        && eq_f(a.size.width, b.size.width)
        && eq_f(a.size.height, b.size.height);
}

#define ASSERT_RECT(got, ex, ey, ew, eh) do { \
    CGRect _g = (got); \
    CGRect _e = CGRectMake((ex), (ey), (ew), (eh)); \
    if (!eq_r(_g, _e)) { \
        fprintf(stderr, "FAIL %s:%d: got (%.2f, %.2f, %.2f, %.2f), want (%.2f, %.2f, %.2f, %.2f)\n", \
                __FILE__, __LINE__, _g.origin.x, _g.origin.y, _g.size.width, _g.size.height, \
                _e.origin.x, _e.origin.y, _e.size.width, _e.size.height); \
        assert(0); \
    } \
} while (0)

static const CGSize kCard = { 260.0, 196.0 };
static const CGSize kBar = { 346.0, 44.0 };
static const CGSize kBloodCard = { 298.0, 192.0 };
static const CGSize kBloodBar = { 344.0, 44.0 };

static void test_priority_branches(void) {
    CGRect vis = CGRectMake(0, 0, 1000, 800);

    // Below wins when there is room (both Setup and Bar).
    CGRect mid = CGRectMake(300, 200, 300, 200);
    ASSERT_RECT(rh_place_anchor(vis, kBar, mid, CGRectNull, CGRectNull, RH_PLACE_BAR), 277, 416, 346, 44);
    ASSERT_RECT(rh_place_anchor(vis, kBar, mid, CGRectNull, CGRectNull, RH_PLACE_SETUP), 277, 416, 346, 44);

    // Side tie breaks to the right (342 pt on both sides), Y clamped to safe bottom (788 - 196 = 592).
    CGRect centerBot = CGRectMake(370, 700, 260, 100);
    ASSERT_RECT(rh_place_anchor(vis, kCard, centerBot, CGRectNull, CGRectNull, RH_PLACE_SETUP), 646, 592, 260, 196);
    // Bar prefers above on the same target.
    ASSERT_RECT(rh_place_anchor(vis, kCard, centerBot, CGRectNull, CGRectNull, RH_PLACE_BAR), 370, 488, 260, 196);

    // Side picks the roomier left.
    CGRect rightish = CGRectMake(500, 700, 160, 100);
    ASSERT_RECT(rh_place_anchor(vis, kCard, rightish, CGRectNull, CGRectNull, RH_PLACE_SETUP), 224, 592, 260, 196);

    // Setup and Bar diverge at bottom-left.
    CGRect leftBot = CGRectMake(12, 700, 100, 100);
    ASSERT_RECT(rh_place_anchor(vis, kCard, leftBot, CGRectNull, CGRectNull, RH_PLACE_SETUP), 128, 592, 260, 196);
    ASSERT_RECT(rh_place_anchor(vis, kCard, leftBot, CGRectNull, CGRectNull, RH_PLACE_BAR), 12, 488, 260, 196);

    // Wide bottom goes above for both.
    CGRect wideBot = CGRectMake(50, 650, 800, 100);
    ASSERT_RECT(rh_place_anchor(vis, kCard, wideBot, CGRectNull, CGRectNull, RH_PLACE_SETUP), 320, 438, 260, 196);
    ASSERT_RECT(rh_place_anchor(vis, kCard, wideBot, CGRectNull, CGRectNull, RH_PLACE_BAR), 320, 438, 260, 196);

    // Tall left-half selection: Bar cannot fit below or above, so picks right, vertically centered.
    CGRect tallLeft = CGRectMake(0, 0, 480, 700);
    CGRect vis960 = CGRectMake(0, 0, 960, 700);
    ASSERT_RECT(rh_place_anchor(vis960, kBar, tallLeft, CGRectNull, CGRectNull, RH_PLACE_BAR), 496, 328, 346, 44);

    // Blood Hex's own card (298x192) and bar (344x44) sizes.
    CGRect vis1440 = CGRectMake(0, 25, 1440, 819);
    CGRect topLeft = CGRectMake(96, 92, 380, 240);
    ASSERT_RECT(rh_place_anchor(vis1440, kBloodCard, topLeft, CGRectNull, CGRectNull, RH_PLACE_SETUP), 137, 348, 298, 192);
    ASSERT_RECT(rh_place_anchor(vis1440, kBloodBar, topLeft, CGRectNull, CGRectNull, RH_PLACE_BAR), 114, 348, 344, 44);
}

static void test_external_tag_avoidance(void) {
    CGRect vis = CGRectMake(0, 0, 1000, 800);
    CGRect target = CGRectMake(50, 400, 800, 200);
    ASSERT_RECT(rh_place_anchor(vis, kCard, target, CGRectNull, CGRectNull, RH_PLACE_SETUP), 320, 188, 260, 196);

    // External tag above lifts the panel past the tag's top.
    CGRect tag = CGRectMake(60, 362, 170, 28);
    ASSERT_RECT(rh_place_anchor(vis, kCard, target, tag, CGRectNull, RH_PLACE_SETUP), 320, 150, 260, 196);

    // Inside tag below target top does not lower the panel.
    CGRect insideTag = CGRectMake(60, 410, 170, 28);
    ASSERT_RECT(rh_place_anchor(vis, kCard, target, insideTag, CGRectNull, RH_PLACE_SETUP), 320, 188, 260, 196);

    // High tag blocking above falls back inside for both Setup and Bar.
    CGRect highTag = CGRectMake(60, 200, 170, 28);
    ASSERT_RECT(rh_place_anchor(vis, kCard, target, highTag, CGRectNull, RH_PLACE_SETUP), 320, 392, 260, 196);
    ASSERT_RECT(rh_place_anchor(vis, kCard, target, highTag, CGRectNull, RH_PLACE_BAR), 320, 392, 260, 196);

    // Side avoidance on 960x700 (safe bottom = 688).
    CGRect vis960 = CGRectMake(0, 0, 960, 700);
    // Right overlaps overhanging tag and cannot shift below it -> flip to left.
    ASSERT_RECT(rh_place_anchor(vis960, kCard, CGRectMake(400, 500, 100, 100),
                                CGRectMake(410, 462, 170, 28), CGRectNull, RH_PLACE_SETUP),
                124, 452, 260, 196);
    // Near left edge with room below tag -> keep right, shift Y down to 452 + 28 + 8 = 488.
    ASSERT_RECT(rh_place_anchor(vis960, kCard, CGRectMake(20, 490, 100, 100),
                                CGRectMake(30, 452, 170, 28), CGRectNull, RH_PLACE_SETUP),
                136, 488, 260, 196);
    // Near left edge with no room below tag -> fall back to above the tag.
    ASSERT_RECT(rh_place_anchor(vis960, kCard, CGRectMake(20, 500, 100, 100),
                                CGRectMake(30, 462, 170, 28), CGRectNull, RH_PLACE_SETUP),
                12, 250, 260, 196);

    // `any_side` fallback: below fails, right overlaps tag with no room to shift, left doesn't fit, above fails.
    CGRect shortVis = CGRectMake(0, 0, 500, 260);
    CGRect tight = CGRectMake(20, 100, 100, 100);
    CGRect blockTag = CGRectMake(30, 60, 170, 28);
    // safe = [12, 12, 476, 236], sBottom = 248; rightX = 136 fits (136+260=396<=488),
    // belowTag = 96, 96+196=292 > 248 (not clear); aboveY = 60-16-196 < 12 (fails); so anySide picks right!
    ASSERT_RECT(rh_place_anchor(shortVis, kCard, tight, blockTag, CGRectNull, RH_PLACE_SETUP), 136, 52, 260, 196);
    ASSERT_RECT(rh_place_anchor(shortVis, kCard, tight, blockTag, CGRectNull, RH_PLACE_BAR), 136, 52, 260, 196);
}

static void test_visible_frame_and_insets(void) {
    // 1440x900 primary with 25 pt menu bar and 75 pt bottom Dock (AppKit Y-up).
    CGRect sf = CGRectMake(0, 0, 1440, 900);
    CGRect vf = CGRectMake(0, 75, 1440, 800);
    CGRect vis = rh_place_local_visible_appkit(sf, vf);
    ASSERT_RECT(vis, 0, 25, 1440, 800);

    // Full visible-frame target -> inside fallback 12 pt above Dock (25 + 800 - 12 = 813).
    CGRect bar = rh_place_anchor(vis, kBar, vis, CGRectNull, CGRectNull, RH_PLACE_BAR);
    ASSERT_RECT(bar, 547, 769, 346, 44);
    assert(eq_f(bar.origin.y + bar.size.height, 813.0));

    // Left Dock (68 pt) and 25 pt menu bar.
    CGRect vfLeft = CGRectMake(68, 0, 1372, 875);
    CGRect visLeft = rh_place_local_visible_appkit(sf, vfLeft);
    ASSERT_RECT(visLeft, 68, 25, 1372, 875);
    CGRect nearLeft = rh_place_anchor(visLeft, kBar, CGRectMake(70, 100, 100, 100), CGRectNull, CGRectNull, RH_PLACE_BAR);
    assert(eq_f(nearLeft.origin.x, 68.0 + RH_PLACE_MARGIN));

    // Right Dock (68 pt) and 25 pt menu bar.
    CGRect vfRight = CGRectMake(0, 0, 1372, 875);
    CGRect visRight = rh_place_local_visible_appkit(sf, vfRight);
    CGRect nearRight = rh_place_anchor(visRight, kBar, CGRectMake(1300, 100, 60, 100), CGRectNull, CGRectNull, RH_PLACE_BAR);
    assert(eq_f(nearRight.origin.x + nearRight.size.width, 1372.0 - RH_PLACE_MARGIN));

    // Unusable visibleFrame falls back to full display bounds.
    ASSERT_RECT(rh_place_local_visible_appkit(CGRectMake(100, 100, 800, 600), CGRectMake(0, 0, 1440, 900)), 0, 0, 800, 600);
    ASSERT_RECT(rh_place_local_visible_appkit(CGRectMake(100, 100, 800, 600), CGRectMake(2000, 2000, 100, 100)), 0, 0, 800, 600);
    ASSERT_RECT(rh_place_local_visible_appkit(CGRectMake(100, 100, 800, 600), CGRectMake(NAN, 0, 100, 100)), 0, 0, 800, 600);
    ASSERT_RECT(rh_place_local_visible_appkit(CGRectMake(0, 0, -10, 40), CGRectMake(0, 0, -10, 40)), 0, 0, 0, 40);
}

static void test_coords_and_multi_display(void) {
    // Primary: 1440x900 (AppKit 0,0,1440,900; CG 0,0,1440,900).
    // Secondary left & shifted down, taller (1920x1080):
    //   AppKit: (-1920, -180, 1920, 1080) -> top = 900 (aligned with primary top).
    //   CG:     (-1920, 0, 1920, 1080).
    // Tertiary above primary (1280x800):
    //   AppKit: (0, 900, 1280, 800) -> top = 1700.
    //   CG:     (0, -800, 1280, 800).
    CGFloat primaryH = 900.0;
    CGRect s0 = CGRectMake(0, 0, 1440, 900);
    CGRect s1 = CGRectMake(-1920, -180, 1920, 1080);
    CGRect s2 = CGRectMake(0, 900, 1280, 800);

    // Round-trip on secondary display with negative X and negative AppKit Y.
    CGRect local1 = CGRectMake(100, 92, 380, 240);
    CGRect cg1 = rh_place_local_to_cg(local1, s1, primaryH);
    ASSERT_RECT(cg1, -1820, 92, 380, 240);
    ASSERT_RECT(rh_place_cg_to_local(cg1, s1, primaryH), 100, 92, 380, 240);

    // Round-trip on tertiary display above primary (negative CG Y).
    CGRect local2 = CGRectMake(80, 50, 400, 300);
    CGRect cg2 = rh_place_local_to_cg(local2, s2, primaryH);
    ASSERT_RECT(cg2, 80, -750, 400, 300);
    ASSERT_RECT(rh_place_cg_to_local(cg2, s2, primaryH), 80, 50, 400, 300);

    // Secondary visibleFrame with 25 pt menu bar and 56 pt bottom Dock.
    CGRect vf1 = CGRectMake(-1920, -124, 1920, 999);
    ASSERT_RECT(rh_place_local_visible_appkit(s1, vf1), 0, 25, 1920, 999);

    // Partially off-screen target clipping and bad-frame rejection.
    CGRect out = CGRectZero;
    assert(rh_place_local_target_cg(s0, primaryH, CGRectMake(-50, 750, 200, 200), &out));
    ASSERT_RECT(out, 0, 750, 150, 150);
    assert(rh_place_local_target_cg(s0, primaryH, CGRectMake(1300, -40, 200, 100), &out));
    ASSERT_RECT(out, 1300, 0, 140, 60);
    assert(!rh_place_local_target_cg(s0, primaryH, CGRectMake(0, 0, 0, 500), &out));
    assert(!rh_place_local_target_cg(s0, primaryH, CGRectMake(1600, 100, 100, 100), &out));
    assert(!rh_place_local_target_cg(s0, primaryH, CGRectMake(NAN, 0, 100, 100), &out));
    assert(!rh_place_local_target_cg(s0, primaryH, CGRectMake(0, 0, 100, INFINITY), &out));
    assert(!rh_place_local_target_cg(s0, NAN, CGRectMake(10, 10, 100, 100), &out));

    // Screen selection picks largest intersection area, or SIZE_MAX when disjoint.
    CGRect screens[3] = { s0, s1, s2 };
    assert(rh_place_best_screen_index(screens, 3, rh_place_cg_to_appkit(cg1, primaryH)) == 1);
    assert(rh_place_best_screen_index(screens, 3, rh_place_cg_to_appkit(cg2, primaryH)) == 2);
    // Straddling s1 and s0: 300 px on s1, 100 px on s0 -> picks s1.
    assert(rh_place_best_screen_index(screens, 3, CGRectMake(-300, 100, 400, 200)) == 1);
    // Straddling s1 and s0: 100 px on s1, 300 px on s0 -> picks s0.
    assert(rh_place_best_screen_index(screens, 3, CGRectMake(-100, 100, 400, 200)) == 0);
    // Disjoint / empty / invalid -> SIZE_MAX (caller falls back to mainScreen).
    assert(rh_place_best_screen_index(screens, 3, CGRectMake(5000, 5000, 100, 100)) == SIZE_MAX);
    assert(rh_place_best_screen_index(screens, 3, CGRectZero) == SIZE_MAX);
    assert(rh_place_best_screen_index(screens, 3, CGRectMake(NAN, 0, 100, 100)) == SIZE_MAX);
    assert(rh_place_best_screen_index(NULL, 0, s0) == SIZE_MAX);
}

static void test_camera_nudge_and_edge_cases(void) {
    CGRect vis = CGRectMake(0, 0, 1000, 800);

    // Empty / missing / non-finite targets use inside bottom-center fallback.
    CGRect badTargets[] = {
        CGRectNull,
        CGRectZero,
        CGRectMake(300, 300, -20, 100),
        CGRectMake(NAN, 300, 100, 100),
        CGRectMake(300, INFINITY, 100, 100),
    };
    for (size_t i = 0; i < sizeof(badTargets) / sizeof(badTargets[0]); i++) {
        ASSERT_RECT(rh_place_anchor(vis, kCard, badTargets[i], CGRectNull, CGRectNull, RH_PLACE_SETUP), 370, 592, 260, 196);
    }

    // Camera nudge moves inside panel right when it fits.
    ASSERT_RECT(rh_place_anchor(vis, kCard, CGRectNull, CGRectNull, CGRectMake(370, 600, 100, 100), RH_PLACE_SETUP),
                482, 592, 260, 196);

    // Camera within 12 pt padding (370 - 360 = 10 < 12) also nudges.
    ASSERT_RECT(rh_place_anchor(vis, kCard, CGRectNull, CGRectNull, CGRectMake(260, 600, 100, 100), RH_PLACE_SETUP),
                372, 592, 260, 196);

    // Camera nudge stays put when it does not fit inside safe right (988).
    ASSERT_RECT(rh_place_anchor(vis, kCard, CGRectNull, CGRectNull, CGRectMake(600, 600, 200, 100), RH_PLACE_SETUP),
                370, 592, 260, 196);

    // Camera nudge respects the target box's right edge (800 - 12 = 788).
    CGRect boxTarget = CGRectMake(200, 30, 600, 770);
    ASSERT_RECT(rh_place_anchor(vis, kCard, boxTarget, CGRectNull, CGRectMake(370, 600, 100, 100), RH_PLACE_SETUP),
                482, 592, 260, 196);
    ASSERT_RECT(rh_place_anchor(vis, kCard, boxTarget, CGRectNull, CGRectMake(500, 600, 100, 100), RH_PLACE_SETUP),
                370, 592, 260, 196);

    // Non-overlapping or invalid camera leaves panel centered.
    ASSERT_RECT(rh_place_anchor(vis, kCard, CGRectNull, CGRectNull, CGRectMake(48, 572, 180, 180), RH_PLACE_SETUP),
                370, 592, 260, 196);
    ASSERT_RECT(rh_place_anchor(vis, kCard, CGRectNull, CGRectNull, CGRectMake(NAN, 600, 100, 100), RH_PLACE_SETUP),
                370, 592, 260, 196);

    // External slot is not affected by camera nudge (matches #4318).
    ASSERT_RECT(rh_place_anchor(vis, kBar, CGRectMake(300, 200, 300, 200), CGRectNull, CGRectMake(280, 416, 100, 100), RH_PLACE_BAR),
                277, 416, 346, 44);

    // Tiny displays center panels with capped margins.
    ASSERT_RECT(rh_place_anchor(CGRectMake(0, 0, 200, 100), kCard, CGRectNull, CGRectNull, CGRectNull, RH_PLACE_SETUP),
                -30, -48, 260, 196);
    ASSERT_RECT(rh_place_anchor(CGRectMake(0, 0, 10, 10), kCard, CGRectNull, CGRectNull, CGRectNull, RH_PLACE_SETUP),
                -125, -93, 260, 196);

    // Tiny 32x32 selection in top-left and bottom-right corners.
    ASSERT_RECT(rh_place_anchor(vis, kBar, CGRectMake(0, 0, 32, 32), CGRectNull, CGRectNull, RH_PLACE_BAR),
                12, 48, 346, 44);
    ASSERT_RECT(rh_place_anchor(vis, kBar, CGRectMake(968, 768, 32, 32), CGRectNull, CGRectNull, RH_PLACE_BAR),
                642, 708, 346, 44);

    // Strict expanded overlap checks.
    CGRect a = CGRectMake(0, 0, 10, 10);
    assert(!rh_place_overlaps_padded(a, CGRectMake(10, 0, 10, 10), 0.0));
    assert(rh_place_overlaps_padded(a, CGRectMake(10, 0, 10, 10), 1.0));
    assert(!rh_place_overlaps_padded(a, CGRectMake(0, 10, 10, 10), 0.0));
    assert(rh_place_overlaps_padded(a, CGRectMake(0, 10, 10, 10), 1.0));
    assert(!rh_place_overlaps_padded(a, CGRectMake(10, 10, 5, 5), 0.0));
    assert(rh_place_overlaps_padded(a, CGRectMake(10, 10, 5, 5), 1.0));
    assert(rh_place_overlaps_padded(a, CGRectMake(5, 5, 10, 10), 0.0));
    assert(!rh_place_overlaps_padded(a, CGRectMake(100, 100, 10, 10), RH_PLACE_MARGIN));
}

static void test_hint_placement(void) {
    CGRect vis = CGRectMake(0, 24, 960, 656); // bottom = 680
    CGRect hr = CGRectZero;

    // Default: 12 pt above bottom of visibleFrame, centered.
    assert(rh_place_hint(vis, 200.0, 18.0, RH_PLACE_HINT_H, false, CGRectNull, &hr));
    ASSERT_RECT(hr, 371, 646, 218, 22);
    assert(eq_f(hr.origin.y + hr.size.height, 680.0 - RH_PLACE_MARGIN));

    // Non-overlapping panel keeps hint visible.
    assert(rh_place_hint(vis, 200.0, 18.0, RH_PLACE_HINT_H, false, CGRectMake(0, 0, 120, 120), &hr));

    // Exact 8 pt clearance boundary does not hide the hint.
    CGRect boundary = CGRectMake(hr.origin.x, hr.origin.y - RH_PLACE_HINT_CLEARANCE - 10.0, hr.size.width, 10.0);
    assert(rh_place_hint(vis, 200.0, 18.0, RH_PLACE_HINT_H, false, boundary, &hr));

    // 7 pt clearance (strictly inside 8 pt) hides the hint in normal mode.
    CGRect tooClose = CGRectMake(hr.origin.x, hr.origin.y - RH_PLACE_HINT_CLEARANCE - 9.0, hr.size.width, 10.0);
    assert(!rh_place_hint(vis, 200.0, 18.0, RH_PLACE_HINT_H, false, tooClose, &hr));

    // In crop mode, moves to top of visibleFrame (24 + 12 = 36) when bottom is covered.
    CGRect cropHr = CGRectZero;
    assert(rh_place_hint(vis, 200.0, 18.0, RH_PLACE_HINT_H, true, tooClose, &cropHr));
    ASSERT_RECT(cropHr, 371, 36, 218, 22);

    // In crop mode, hides if both bottom and top are covered.
    assert(!rh_place_hint(vis, 200.0, 18.0, RH_PLACE_HINT_H, true, CGRectMake(0, 0, 960, 700), &cropHr));

    // Narrow display clamps width to vw - 2 * MARGIN; ultra-tiny hides.
    assert(rh_place_hint(CGRectMake(0, 0, 120, 200), 200.0, 24.0, 24.0, false, CGRectNull, &hr));
    ASSERT_RECT(hr, 12, 164, 96, 24);
    assert(!rh_place_hint(CGRectMake(0, 0, 48, 200), 200.0, 24.0, 24.0, false, CGRectNull, &hr));
    assert(!rh_place_hint(CGRectMake(0, 0, 400, 20), 200.0, 24.0, 24.0, false, CGRectNull, &hr));
}

static void test_window_frames_and_processing(void) {
    const CGFloat padX = 28.0, padTop = 24.0, padBot = 44.0, edge = 4.0;
    // Secondary display: 1440x900 at (-1440, 0), 25 pt menu bar, 56 pt bottom Dock.
    CGRect sf = CGRectMake(-1440, 0, 1440, 900);
    CGRect vf = CGRectMake(-1440, 56, 1440, 819);

    // Full-screen live bar: content sits 12 pt above Dock (AppKit y = 68), centered at x = -720.
    CGRect liveFull = rh_place_live_window(sf, vf, kBloodBar, CGRectNull, CGRectNull,
                                           edge, padX, padTop, padBot, false, CGPointZero);
    ASSERT_RECT(liveFull, -720 - 172 - padX, 68 - padBot, 344 + 56, 44 + 68);

    // Top-left area (local 96, 92, 380, 240): bar below at local (114, 348, 344, 44).
    // AppKit bar: x = -1440 + 114 = -1326, y = 900 - (348 + 44) = 508.
    CGRect liveArea = rh_place_live_window(sf, vf, kBloodBar, CGRectMake(96, 92, 380, 240), CGRectNull,
                                           edge, padX, padTop, padBot, false, CGPointZero);
    ASSERT_RECT(liveArea, -1326 - padX, 508 - padBot, 400, 112);

    // Processing pill inherits exact horizontal midpoint and Y of the anchored live bar.
    CGFloat pillW = 136.0;
    CGRect procArea = rh_place_processing_window(sf, vf, liveArea, pillW, 44.0, edge, padX, padTop, padBot);
    assert(eq_f(procArea.origin.y, liveArea.origin.y));
    assert(eq_f(CGRectGetMidX(procArea), CGRectGetMidX(liveArea)));
    assert(eq_f(procArea.size.width, pillW + padX * 2.0));

    // Saved (user-dragged) live origin is preserved.
    CGPoint dragged = CGPointMake(-1000, 300);
    CGRect liveDrag = rh_place_live_window(sf, vf, kBloodBar, CGRectMake(96, 92, 380, 240), CGRectNull,
                                           edge, padX, padTop, padBot, true, dragged);
    ASSERT_RECT(liveDrag, -1000, 300, 400, 112);
    CGRect procDrag = rh_place_processing_window(sf, vf, liveDrag, pillW, 44.0, edge, padX, padTop, padBot);
    assert(eq_f(procDrag.origin.y, liveDrag.origin.y));
    assert(eq_f(CGRectGetMidX(procDrag), CGRectGetMidX(liveDrag)));

    // Processing pill clamps inside visibleFrame when a dragged live bar sat over the Dock or menu bar.
    CGRect overDock = CGRectMake(-920, 4 - padBot, 400, 112); // barY = 4 < vf.minY (56)
    CGRect procDock = rh_place_processing_window(sf, vf, overDock, pillW, 44.0, edge, padX, padTop, padBot);
    assert(eq_f(procDock.origin.y + padBot, 56.0 + edge));

    CGRect overMenu = CGRectMake(-920, 860 - padBot, 400, 112); // barY = 860, top = 904 > vf.maxY (875)
    CGRect procMenu = rh_place_processing_window(sf, vf, overMenu, pillW, 44.0, edge, padX, padTop, padBot);
    assert(eq_f(procMenu.origin.y + padBot + 44.0, 875.0 - edge));

    // Setup window keeps the card at its exact anchored screen position when a menu opens on the left and shifts up.
    CGRect cardLocal = CGRectMake(1130, 640, 298, 192); // bottom-right of visibleFrame
    CGPoint cardInViewClosed = CGPointZero;
    CGRect winClosed = rh_place_setup_window(sf, cardLocal, CGRectNull, padX, padTop, padBot, &cardInViewClosed, NULL);
    assert(eq_f(cardInViewClosed.x, padX) && eq_f(cardInViewClosed.y, padTop));
    CGRect cardAkClosed = CGRectMake(winClosed.origin.x + cardInViewClosed.x,
                                     CGRectGetMaxY(winClosed) - cardInViewClosed.y - 192, 298, 192);
    ASSERT_RECT(cardAkClosed, -1440 + 1130, 900 - (640 + 192), 298, 192);

    CGRect menuLeft = CGRectMake(840, 418, 282, 418); // left of card, taller (extends above card)
    CGPoint cardInViewOpen = CGPointZero;
    CGRect winLocalOpen = CGRectZero;
    CGRect winOpen = rh_place_setup_window(sf, cardLocal, menuLeft, padX, padTop, padBot, &cardInViewOpen, &winLocalOpen);
    CGRect cardAkOpen = CGRectMake(winOpen.origin.x + cardInViewOpen.x,
                                   CGRectGetMaxY(winOpen) - cardInViewOpen.y - 192, 298, 192);
    assert(eq_r(cardAkOpen, cardAkClosed));
    assert(CGRectContainsRect(winLocalOpen, cardLocal));
    assert(CGRectContainsRect(winLocalOpen, menuLeft));
}

int main(void) {
    test_priority_branches();
    test_external_tag_avoidance();
    test_visible_frame_and_insets();
    test_coords_and_multi_display();
    test_camera_nudge_and_edge_cases();
    test_hint_placement();
    test_window_frames_and_processing();
    printf("rec_hud_placement_tests: ok\n");
    return 0;
}
