// Headless ASan+UBSan tests for the macOS Meeting bar v2 (Option A).
// Steps springs, meters, and rim motion on synthetic time and paints into offscreen bitmaps.
// No window is ordered front, no display wakes, and no sound plays.
#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void hex_mac_wake_ui(void) {}

#import "meeting_capsule_mac.m"

static const double DT = 1.0 / 120.0;

static HexCapsuleSurfaceView *make_surface(uint64_t kind, BOOL expanded, uint64_t flags,
                                           uint64_t elapsed, uint64_t countdown,
                                           NSString *title, NSString *sub, NSString *url) {
    NSSize sz = mb_compute_size(kind, expanded, flags, elapsed, countdown > 0, title, sub, url);
    NSSize ws = NSMakeSize(sz.width + 2.0 * MB_PAD_X, sz.height + MB_PAD_TOP + MB_PAD_BOT);
    HexCapsuleSurfaceView *v = [[HexCapsuleSurfaceView alloc] initWithFrame:NSMakeRect(0.0, 0.0, ws.width, ws.height)];
    v.kind = kind;
    v.corner = 1; // top-right
    v.expanded = expanded;
    v.flags = flags;
    v.elapsedSec = elapsed;
    v.countdownSec = countdown;
    v.countdownRem = (double)countdown;
    v.stayLeft = MB_READY_STAY;
    v.titleText = title ?: @"";
    v.subtitleText = sub ?: @"";
    v.urlText = url ?: @"";
    v.targetSize = sz;
    [v snapAll];
    return v;
}

static size_t render_pill(HexCapsuleSurfaceView *v) {
    size_t w = (size_t)ceil(fmax(2.0, v->stage.w.x) * 2.0);
    size_t h = (size_t)ceil(fmax(2.0, v->stage.h.x) * 2.0);
    uint8_t *px = (uint8_t *)calloc(w * h, 4);
    assert(px != NULL);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(px, w, h, 8, w * 4, cs,
                                             (CGBitmapInfo)(kCGBitmapByteOrder32Host | kCGImageAlphaPremultipliedFirst));
    assert(ctx != NULL);
    CGContextTranslateCTM(ctx, 0.0, (CGFloat)h);
    CGContextScaleCTM(ctx, 2.0, -2.0);
    [v paintPillInContext:ctx dpp:2.0];
    CGContextRelease(ctx);
    CGColorSpaceRelease(cs);
    size_t lit = 0;
    for (size_t i = 0; i < w * h; i++) {
        if (px[i * 4 + 3] > 8) lit++;
    }
    free(px);
    return lit;
}

static void test_sizes_and_card_layout(void) {
    assert(mb_kind_valid(MC_KIND_RECORDING));
    assert(mb_kind_valid(MC_KIND_OFFER));
    assert(mb_kind_valid(MC_KIND_CALL_ENDED));
    assert(mb_kind_valid(MC_KIND_REMINDER));
    assert(mb_kind_valid(MC_KIND_SAVED));
    assert(mb_kind_valid(MC_KIND_SAVING));
    assert(!mb_kind_valid(MC_KIND_HIDDEN));
    assert(!mb_kind_valid(MC_KIND_AUTO_REC));
    assert(!mb_kind_valid(99));

    NSSize compact = mb_compute_size(MC_KIND_RECORDING, NO, kCapFlagShowSwitches, 42, NO, @"Design sync", @"", @"");
    assert(compact.height == 36.0 && compact.width > 80.0 && compact.width < 200.0);
    NSSize muted = mb_compute_size(MC_KIND_RECORDING, NO, kCapFlagShowSwitches | kCapFlagMuted, 42, NO, @"Design sync", @"", @"");
    assert(muted.height == 36.0 && muted.width > compact.width);
    NSSize card = mb_compute_size(MC_KIND_RECORDING, YES, kCapFlagShowSwitches, 42, NO, @"Design sync", @"", @"");
    assert(card.width == 272.0 && card.height == 193.0);

    // Every non-compact bar is 44 pt tall.
    assert(mb_compute_size(MC_KIND_OFFER, NO, 0, 0, NO, @"Design sync", @"Zoom", @"").height == 44.0);
    assert(mb_compute_size(MC_KIND_OFFER, YES, kCapFlagOfferCanAlways, 0, NO, @"Design sync", @"Zoom", @"").height == 44.0);
    assert(mb_compute_size(MC_KIND_CALL_ENDED, NO, 0, 120, YES, @"Zoom", @"", @"").height == 44.0);
    assert(mb_compute_size(MC_KIND_REMINDER, NO, 0, 0, NO, @"Standup", @"in 2 min", @"https://example.com").height == 44.0);
    assert(mb_compute_size(MC_KIND_SAVING, NO, 0, 0, NO, @"", @"", @"").height == 44.0);
    assert(mb_compute_size(MC_KIND_SAVED, NO, 0, 180, NO, @"Design sync", @"", @"").height == 44.0);

    // Right-anchored corner keeps the right edge fixed as compact grows into the card.
    NSSize bounds = NSMakeSize(400.0, 300.0);
    NSRect rc = cap_pill_in_bounds(bounds, compact, 1, NO);
    NSRect re = cap_pill_in_bounds(bounds, card, 1, NO);
    assert(fabs(NSMaxX(rc) - NSMaxX(re)) < 1e-6 && fabs(NSMinY(rc) - NSMinY(re)) < 1e-6);

    // Card chips: thirds of (272 - 16 - 12), 6 pt gap, y = 44 (strictly below 36 pt compact hover area).
    CGRect c0 = mb_card_chip_rect(0);
    CGRect c1 = mb_card_chip_rect(1);
    CGRect c2 = mb_card_chip_rect(2);
    CGFloat wantW = (272.0 - 16.0 - 12.0) / 3.0;
    assert(fabs(c0.size.width - wantW) < 1e-6 && c0.origin.x == 8.0 && c0.origin.y == 44.0 && c0.size.height == 32.0);
    assert(fabs(c1.origin.x - (CGRectGetMaxX(c0) + 6.0)) < 1e-6);
    assert(fabs(c2.origin.x - (CGRectGetMaxX(c1) + 6.0)) < 1e-6);
    assert(fabs(CGRectGetMaxX(c2) - (272.0 - 8.0)) < 1e-6);
    CGRect compactBand = CGRectMake(0.0, 0.0, MB_CARD_W, MB_REST_H);
    assert(!CGRectIntersectsRect(c2, compactBand));
    assert(!CGRectIntersectsRect(mb_card_stop_only_rect(), compactBand));

    // Rows at y = 91, 123, 155, each 32 pt tall.
    assert(mb_card_row_rect(0).origin.y == 91.0 && mb_card_row_rect(0).size.height == 32.0);
    assert(mb_card_row_rect(1).origin.y == 123.0 && mb_card_row_rect(1).size.height == 32.0);
    assert(mb_card_row_rect(2).origin.y == 155.0 && mb_card_row_rect(2).size.height == 32.0);
}

static void test_split_meter_and_mute(void) {
    assert(MB_BARS == 11 && fabs(mb_meter_w() - 42.0) < 1e-6);
    HgMeter you = { 0 };
    HgMeter call = { 0 };
    for (int i = 0; i < 12; i++) {
        hg_meter_feed(&you, 0.06);
        hg_meter_feed(&call, 0.0);
        hg_meter_step(&you, DT);
        hg_meter_step(&call, DT);
    }
    MbBarSample live = mb_sample_bar(&you, &call, 5, 0.0, true, 0.0, 1.0);
    assert(live.you_h > 4.5 && live.you_h <= MB_BAR_HALF);
    assert(live.call_h < 2.0 && live.call_h >= MB_BAR_REST);
    assert(live.you_a >= 0.34 - 1e-9 && live.you_a <= 0.90 + 1e-9);
    assert(live.call_a >= 0.40 - 1e-9 && live.call_a <= 0.98 + 1e-9);

    // Muted: You bars flatten to 1.5 pt and dim by 62%; Call stays unaffected.
    MbBarSample muted = mb_sample_bar(&you, &call, 5, 0.0, true, 1.0, 1.0);
    assert(fabs(muted.you_h - MB_BAR_REST) < 1e-6);
    assert(fabs(muted.you_a - 0.34 * (1.0 - 0.62)) < 1e-6);
    assert(fabs(muted.call_h - live.call_h) < 1e-6);

    // Call-only drives the lower bars and feeds the rim at 0.86x.
    for (int i = 0; i < 12; i++) {
        hg_meter_feed(&call, 0.06);
        hg_meter_step(&call, DT);
    }
    MbBarSample both = mb_sample_bar(&you, &call, 5, 0.0, true, 0.0, 1.0);
    assert(both.call_h > 4.5);
    HexRimAim aim = mb_rim_aim(MB_HEAD, false, false, false, 0.2, 0.5, 1.0);
    assert(aim.sanguine && !aim.amber && !aim.orbit && fabs(aim.level - 0.43) < 1e-6);
}

static void test_silence_settles_to_zero_gpu(void) {
    HexCapsuleSurfaceView *v = make_surface(MC_KIND_RECORDING, NO, kCapFlagShowSwitches, 10, 0, @"Sync", @"", @"");
    v->rim = hex_rim_at_rest(true);
    for (int i = 0; i < 30; i++) {
        hg_meter_feed(&v->you, 0.05);
        [v stepBy:DT reduced:NO];
    }
    assert(v->act > 0.8 && v->meterActive);
    // Steady talking with no spring moving uses the 30 Hz tier, not 120 Hz.
    int talkTier = mb_frame_tier(false, false, false, false, MB_HEAD, false,
                                 v->meterActive, v->act, v->rimStatus, &v->rim, false, false);
    assert(talkTier == MB_TIER_STEADY);

    // Silence: act decays (2.2 s tau) and settles to 0 after ~10-12 s, then rim is HEX_RIM_STILL and tier is NONE.
    hg_meter_feed(&v->you, 0.0);
    for (int i = 0; i < 120 * 14; i++) {
        [v stepBy:DT reduced:NO];
    }
    assert(v->act == 0.0 && !v->meterActive && v->rimStatus == HEX_RIM_STILL);
    int restTier = mb_frame_tier(false, false, false, false, MB_HEAD, false,
                                 v->meterActive, v->act, v->rimStatus, &v->rim, false, false);
    assert(restTier == MB_TIER_NONE);
}

static void test_paused_saving_saved_and_reduced(void) {
    // Paused: Sanguine cools to 0, amber_w -> 1, settles to HEX_RIM_STILL and MB_TIER_NONE.
    HexCapsuleSurfaceView *v = make_surface(MC_KIND_RECORDING, NO, kCapFlagShowSwitches, 65, 0, @"Sync", @"", @"");
    v->rim = hex_rim_at_rest(true);
    v.flags = kCapFlagShowSwitches | kCapFlagPaused;
    v.targetSize = mb_compute_size(MC_KIND_RECORDING, NO, v.flags, 65, NO, @"Sync", @"", @"");
    BOOL mv = YES;
    for (int i = 0; i < 180; i++) mv = [v stepBy:DT reduced:NO];
    HexGlassRimState ps = hex_rim_state(&v->rim);
    assert(!mv && ps.sanguine_w == 0.0f && ps.amber_w == 1.0f && v->rimStatus == HEX_RIM_STILL);
    assert(mb_frame_tier(mv, false, false, false, MB_HEAD, false, v->meterActive, v->act, v->rimStatus, &v->rim, false, false) == MB_TIER_NONE);

    // Saving: rim undocks and orbits at 120 Hz tier; words only (zero hit rects).
    v = make_surface(MC_KIND_SAVING, NO, 0, 0, 0, @"", @"", @"");
    v->rim = hex_rim_at_rest(true);
    for (int i = 0; i < 180; i++) [v stepBy:DT reduced:NO];
    HexGlassRimState ss = hex_rim_state(&v->rim);
    assert(ss.sanguine_w == 1.0f && ss.dock_t == 0.0f && ss.voice >= 0.79f && ss.strength > 1.29f && ss.zoom > 1.21f);
    assert(mb_frame_tier(false, false, false, false, MB_SAVING, false, false, 0.0, v->rimStatus, &v->rim, false, false) == MB_TIER_FAST);
    assert(render_pill(v) > 200 && v->hitCount == 0);

    // Saved: green kiss via hex_rim_sent, then calm clear glass.
    v = make_surface(MC_KIND_SAVED, NO, 0, 180, 0, @"Design sync", @"", @"");
    hex_rim_sent(&v->rim);
    for (int i = 0; i < 32; i++) [v stepBy:DT reduced:NO];
    assert(hex_rim_state(&v->rim).sent_w > 0.9f);
    for (int i = 0; i < 320; i++) [v stepBy:DT reduced:NO];
    assert(hex_rim_state(&v->rim).sent_w == 0.0f && hex_rim_state(&v->rim).sanguine_w == 0.0f);

    // Reduce Motion: Saving stays docked and snaps sizes.
    v = make_surface(MC_KIND_SAVING, NO, 0, 0, 0, @"", @"", @"");
    v->rim = hex_rim_at_rest(true);
    for (int i = 0; i < 180; i++) [v stepBy:DT reduced:YES];
    assert(hex_rim_state(&v->rim).dock_t == 1.0f && v->rimStatus == HEX_RIM_STILL);
    assert(mb_frame_tier(false, false, false, false, MB_SAVING, true, false, 0.0, v->rimStatus, &v->rim, false, false) == MB_TIER_NONE);
}

static void test_pill_first_exit_no_red_ember(void) {
    // Expanded card exits pill-first (height drops faster than width), holds alpha for 70 ms, and never flares red.
    HexCapsuleSurfaceView *v = make_surface(MC_KIND_RECORDING, YES, kCapFlagShowSwitches, 90, 0, @"Design sync", @"", @"");
    v->rim = hex_rim_at_rest(true);
    double w0 = v->stage.w.x;
    double h0 = v->stage.h.x;
    mb_stage_leave(&v->stage);
    for (int f = 1; !mb_stage_gone(&v->stage); f++) {
        [v stepBy:DT reduced:NO];
        assert(f < 80);
        if (v->stage.h.x > MB_BAR_H * 1.15) {
            assert(v->stage.h.x / h0 < v->stage.w.x / w0);
        }
        if (f <= 8) assert(v->stage.alpha.x == 1.0); // 70 ms hold
        if (f == 16) assert(v->stage.alpha.x < 0.9);
        assert(v->rim.sanguine.to == 0.0);
    }
    assert(v->stage.w.x < 60.0 && v->stage.h.x <= MB_BAR_H);

    // Leaving from Saved or Offer stays at sanguine_w == 0 (no red ember).
    HexCapsuleSurfaceView *sv = make_surface(MC_KIND_SAVED, NO, 0, 120, 0, @"Sync", @"", @"");
    mb_stage_leave(&sv->stage);
    for (int f = 0; f < 40; f++) {
        [sv stepBy:DT reduced:NO];
        HexGlassRimState rs = hex_rim_state(&sv->rim);
        assert(rs.sanguine_w == 0.0f && rs.amber_w == 0.0f);
    }
}

static void test_paint_hits_and_shell_layers(void) {
    // Expanded card with switches: all 6 tags present, Stop strictly below compact 36 pt header.
    HexCapsuleSurfaceView *card = make_surface(MC_KIND_RECORDING, YES, kCapFlagShowSwitches, 125, 0, @"Weekly architecture review", @"", @"");
    assert(render_pill(card) > 1000);
    NSRect sr = [card currentShellRect];
    CGRect stopR = [card hitRectForTag:kCapTagStop];
    assert(!CGRectIsNull(stopR) && stopR.origin.y >= sr.origin.y + MB_CHIP_Y - 0.1);
    assert(stopR.origin.y > sr.origin.y + MB_REST_H);
    assert(!CGRectIsNull([card hitRectForTag:kCapTagMute]));
    assert(!CGRectIsNull([card hitRectForTag:kCapTagPause]));
    assert(!CGRectIsNull([card hitRectForTag:kCapTagCopyPrompt]));
    assert(!CGRectIsNull([card hitRectForTag:kCapTagCopy]));
    assert(!CGRectIsNull([card hitRectForTag:kCapTagOpen]));

    // Expanded card without switches: Mute/Pause omitted, Stop still below 36 pt.
    HexCapsuleSurfaceView *cardNoSw = make_surface(MC_KIND_RECORDING, YES, 0, 125, 0, @"Sync", @"", @"");
    assert(render_pill(cardNoSw) > 800);
    assert(CGRectIsNull([cardNoSw hitRectForTag:kCapTagMute]));
    assert(CGRectIsNull([cardNoSw hitRectForTag:kCapTagPause]));
    assert([cardNoSw hitRectForTag:kCapTagStop].origin.y > [cardNoSw currentShellRect].origin.y + MB_REST_H);

    // Offer & rules flag gating.
    HexCapsuleSurfaceView *off = make_surface(MC_KIND_OFFER, NO, kCapFlagOfferCanAlways, 0, 0, @"Record Design sync?", @"Zoom", @"");
    assert(render_pill(off) > 400);
    assert(!CGRectIsNull([off hitRectForTag:kCapTagRecord]));
    assert(!CGRectIsNull([off hitRectForTag:kCapTagOfferMore]));
    assert(!CGRectIsNull([off hitRectForTag:kCapTagDismiss]));

    HexCapsuleSurfaceView *offMin = make_surface(MC_KIND_OFFER, NO, 0, 0, 0, @"Record call?", @"", @"");
    assert(render_pill(offMin) > 300 && CGRectIsNull([offMin hitRectForTag:kCapTagOfferMore]));

    HexCapsuleSurfaceView *rules = make_surface(MC_KIND_OFFER, YES, 0, 0, 0, @"Record call?", @"Browser", @"");
    assert(render_pill(rules) > 300 && CGRectIsNull([rules hitRectForTag:kCapTagAlways]));
    assert(!CGRectIsNull([rules hitRectForTag:kCapTagNever]) && !CGRectIsNull([rules hitRectForTag:kCapTagOfferCancel]));

    // Call ended, reminder, saved.
    HexCapsuleSurfaceView *ended = make_surface(MC_KIND_CALL_ENDED, NO, 0, 300, 22, @"Zoom", @"", @"");
    assert(render_pill(ended) > 500 && !CGRectIsNull([ended hitRectForTag:kCapTagKeep]) && !CGRectIsNull([ended hitRectForTag:kCapTagStop]));

    HexCapsuleSurfaceView *rem = make_surface(MC_KIND_REMINDER, NO, 0, 0, 0, @"Standup", @"Starts in 2m", @"https://example.com");
    assert(render_pill(rem) > 500 && !CGRectIsNull([rem hitRectForTag:kCapTagJoin]) && !CGRectIsNull([rem hitRectForTag:kCapTagRecord]));

    HexCapsuleSurfaceView *remNoUrl = make_surface(MC_KIND_REMINDER, NO, 0, 0, 0, @"Standup", @"Starts in 2m", @"");
    assert(render_pill(remNoUrl) > 400 && CGRectIsNull([remNoUrl hitRectForTag:kCapTagJoin]));

    HexCapsuleSurfaceView *saved = make_surface(MC_KIND_SAVED, NO, kCapFlagCopiedPrompt | kCapFlagCopiedMd, 942, 0, @"Design sync", @"", @"");
    assert(render_pill(saved) > 500);
    assert(!CGRectIsNull([saved hitRectForTag:kCapTagCopyPrompt]));
    assert(!CGRectIsNull([saved hitRectForTag:kCapTagCopy]));
    assert(!CGRectIsNull([saved hitRectForTag:kCapTagOpen]));
    assert(!CGRectIsNull([saved hitRectForTag:kCapTagDismiss]));

    // Shell fallback when HexGlassRim returns nil.
    hex_glass_rim_set_shader_path(@"libs/hex/host/mac/hex_host.h");
    HexCapsuleSurfaceView *fb = make_surface(MC_KIND_RECORDING, NO, kCapFlagShowSwitches, 5, 0, @"Sync", @"", @"");
    [fb installGlass:YES];
    [fb syncShell];
    assert(fb->shell->metalRim == nil && fb->shell->glass.content.layer.borderWidth == 0.5);
    assert(fabs(fb->shell->radius - MB_REST_R) < 1e-6);

    // Shell with Metal rim (when a GPU is present): borderWidth = 0, metalRim under ink, clipsToBounds = NO.
    if (MTLCreateSystemDefaultDevice() != nil) {
        hex_glass_rim_set_shader_path(@"shaders/hex_hud.metal");
        HexCapsuleSurfaceView *lit = make_surface(MC_KIND_RECORDING, YES, kCapFlagShowSwitches, 5, 0, @"Sync", @"", @"");
        [lit installGlass:YES];
        [lit syncShell];
        HexMeetShell *sh = lit->shell;
        assert(sh->metalRim != nil);
        assert(sh->glass.content.layer.borderWidth == 0.0);
        assert(!sh->glass.content.clipsToBounds);
        assert(sh->metalRim.layer.superlayer == sh->glass.content.layer);
        assert(sh->ink.superlayer == sh->glass.content.layer);
        assert(sh->metalRim.layer.zPosition < sh->ink.zPosition);
        assert(sh->ink.backgroundColor == NULL);
        [sh->ink setNeedsDisplay];
        [sh->ink displayIfNeeded];
        assert(sh->ink.contentsAreFlipped && sh->ink.contents != nil);
        assert(sh->light.reach_from == MB_REACH_FROM && sh->light.reach_to == MB_REACH_TO);
        assert(sh->metalRim.drawn == 0 && sh->metalRim.layer.hidden); // not in a window
    }
}

static void test_hover_guard_and_abi_without_window(void) {
    while (hex_mac_meeting_capsule_poll() != 0) {}

    // Controller hover-suppression after clicking Record (panel is never ordered front).
    HexMeetingCapsule *c = [[HexMeetingCapsule alloc] init];
    c.kind = MC_KIND_OFFER;
    [c capsuleSurfaceAction:kCapTagRecord];
    assert(c.recordClicked && hex_mac_meeting_capsule_poll() == kCapTagRecord);

    c.kind = MC_KIND_RECORDING;
    c.surface.kind = MC_KIND_RECORDING;
    c.suppressHoverUntilExit = YES;
    [c capsuleSurfaceHoverChanged:YES];
    assert(!c.expanded); // resting pointer does not auto-open card
    [c capsuleSurfaceHoverChanged:NO];
    assert(!c.suppressHoverUntilExit);
    [c capsuleSurfaceHoverChanged:YES];
    assert(c.expanded); // re-entering opens the card

    // Paused clock keeps counting wall time.
    c.flags = kCapFlagPaused;
    c.elapsedBaseSec = 100;
    c.elapsedBaseTime = 10.0;
    c.elapsedValid = YES;
    assert([c currentElapsedAt:15.2] == 105);

    // Pointer hover sets hoveredTag, wakes the hover spring to 1.0, and clears on handlePointerOutside.
    HexCapsuleSurfaceView *hv = make_surface(MC_KIND_RECORDING, YES, kCapFlagShowSwitches, 12, 0, @"Sync", @"", @"");
    assert(render_pill(hv) > 800);
    CGRect muteR = [hv hitRectForTag:kCapTagMute];
    assert(!CGRectIsNull(muteR));
    [hv handlePointerAt:NSMakePoint(CGRectGetMidX(muteR), CGRectGetMidY(muteR))];
    assert(hv.hoveredTag == kCapTagMute && hv.pointerInside);
    for (int i = 0; i < 30; i++) [hv stepBy:1.0 / 60.0 reduced:NO];
    assert(hv->hov[kCapTagMute].x > 0.99);
    [hv handlePointerOutside];
    assert(hv.hoveredTag == 0 && !hv.pointerInside && !hv.pointerInTarget);
    for (int i = 0; i < 40; i++) [hv stepBy:1.0 / 60.0 reduced:NO];
    assert(hv->hov[kCapTagMute].x < 0.01);

    // Dual levels clamp NaN and ignore mic when muted.
    c.flags = kCapFlagMuted;
    [c applyLevelsMic:0.5f sys:0.25f];
    assert(c.hasDualLevels && c.surface->you.in == 0.0 && fabs(c.surface->call.in - 0.25) < 1e-6);
    [c applyLevelsMic:NAN sys:NAN];
    assert(c.surface->you.in == 0.0 && c.surface->call.in == 0.0);

    // Always dark appearance, and inside the panel inkView.layer sits directly above metalRim.layer.
    assert([c.panel.appearance.name isEqualToString:NSAppearanceNameDarkAqua]);
    if (c.surface->shell->metalRim != nil) {
        [c.surface syncShell];
        CALayer *ground = c.surface->shell->glass.content.layer;
        CALayer *inkL = c.surface->shell->ink;
        CALayer *rimL = c.surface->shell->metalRim.layer;
        assert(rimL.superlayer == ground && inkL.superlayer == ground);
        assert(rimL.zPosition < inkL.zPosition);
        assert(ground.borderWidth == 0.0 && !c.surface->shell->glass.content.clipsToBounds);
    }
    [c closeCapsule];
}

int main(void) {
    @autoreleasepool {
        // Safe no-ops before AppKit lazily creates NSApp (never orders a window front).
        if (!NSApp) {
            assert(hex_mac_meeting_capsule_update(1, 1, 0, 0, 0, 0.2f, NULL, 0, NULL, 0, NULL, 0) == 0);
            assert(hex_mac_meeting_capsule_levels(0.2f, 0.4f) == 0);
        }
        test_sizes_and_card_layout();
        test_split_meter_and_mute();
        test_silence_settles_to_zero_gpu();
        test_paused_saving_saved_and_reduced();
        test_pill_first_exit_no_red_ember();
        test_paint_hits_and_shell_layers();
        test_hover_guard_and_abi_without_window();
        printf("ok: meeting_capsule_tests (7 suites)\n");
    }
    return 0;
}
