// Headless tests for the shared glass (hex_glass_kit.h): what the voice meter does with real loudness, how the
// glass is built on this system and on one without it, that symbols and controls land where they are asked to, and
// that clicks in the recording HUD and the screenshot editor land on what they draw.
// No window opens, no display wakes and no sound plays.
#include <assert.h>
#include <stdio.h>
void hex_mac_wake_ui(void) {}
#import "hud_glass_mac.m"
#import "rec_hud_mac.m"
#import "shot_editor_mac.m"
#import "screen_picker_toolbar.h"
#import "screen_picker_reticle.h"

static BOOL near(CGFloat a, CGFloat b) { return fabs(a - b) <= 0.51; }
static double rms_at(double db) { return pow(10.0, db / 20.0); }
// The tallest the middle bar gets in `sec` of a voice at `db`: syllables, four a second, with air between them.
static double tallest(HgMeter *m, double db, double sec, double *now) {
    double most = 0.0;
    for (int i = 0; i < (int)(sec * 120.0); i++) {
        *now += 1.0 / 120.0;
        double word = 0.5 - 0.5 * cos(*now * 2.0 * M_PI * 4.0);
        hg_meter_feed(m, rms_at(db) * word);
        hg_meter_step(m, 1.0 / 120.0);
        most = fmax(most, hg_meter_bar(m, 6, 13, *now, true));
    }
    return most;
}
static void test_voice(void) {
    assert(hg_voice_level(0.0) == 0.0 && hg_voice_level(rms_at(-70.0)) == 0.0 && hg_voice_level(1.0) == 1.0);
    double last = -1.0; // silence, a whisper, a normal voice, a loud one: each plainly taller than the one before
    const double rms[] = { 0.0008, 0.004, 0.02, 0.1 };
    for (int i = 0; i < 4; i++) { double v = hg_voice_level(rms[i]); assert(v > last + (i ? 0.15 : 0.0)); last = v; }

    double now = 0.0, quiet, whisper, normal, loud;
    HgMeter m = { 0 };
    quiet = tallest(&m, -66.0, 2.0, &now);
    assert(quiet < 0.09);
    m = (HgMeter){ 0 };
    whisper = tallest(&m, -46.0, 4.0, &now);
    m = (HgMeter){ 0 };
    normal = tallest(&m, -34.0, 4.0, &now);
    m = (HgMeter){ 0 };
    loud = tallest(&m, -18.0, 4.0, &now);
    assert(whisper > 0.35 && normal > 0.5 && loud > 0.85 && whisper < normal && normal < loud);

    // A steady hum is learned as the room, and speech over it still shows.
    m = (HgMeter){ 0 };
    for (int i = 0; i < 120 * 20; i++) { hg_meter_feed(&m, rms_at(-44.0)); hg_meter_step(&m, 1.0 / 120.0); }
    assert(m.voice.level < 0.05);
    assert(tallest(&m, -24.0, 1.0, &now) > 0.5);

    // It rises within a frame or two of a word, falls over several, ripples outward, and never goes on by itself.
    m = (HgMeter){ 0 };
    for (int i = 0; i < 6; i++) { hg_meter_feed(&m, 0.05); hg_meter_step(&m, 1.0 / 120.0); }
    double up = hg_meter_bar(&m, 6, 13, 0.0, true);
    assert(up > 0.5 && hg_meter_bar(&m, 5, 13, 0.0, true) < up && hg_meter_bar(&m, 0, 13, 0.0, true) < 0.09);
    for (int i = 0; i < 6; i++) { hg_meter_feed(&m, 0.0); hg_meter_step(&m, 1.0 / 120.0); }
    assert(hg_meter_bar(&m, 6, 13, 0.0, true) > up * 0.5);
    int n = 0;
    while (hg_meter_step(&m, 1.0 / 120.0)) assert(++n < 300);
    assert(m.voice.level == 0.0);
    // The same sound at any frame rate, and a bad reading is silence.
    HgMeter a = { 0 }, b = { 0 };
    for (int i = 0; i < 60; i++) { hg_meter_feed(&a, 0.03); hg_meter_step(&a, 1.0 / 60.0); }
    for (int i = 0; i < 240; i++) { hg_meter_feed(&b, 0.03); hg_meter_step(&b, 1.0 / 240.0); }
    assert(fabs(a.voice.level - b.voice.level) < 0.02);
    hg_meter_feed(&a, NAN);
    hg_meter_step(&a, 0.05);
    assert(isfinite(a.voice.level) && isfinite(hg_meter_bar(&a, 3, 13, 1.0, false)));
}
static void test_glass(void) {
    Class cls = NSClassFromString(@"NSGlassEffectView");
    for (int liquid = 0; liquid < 2; liquid++) for (int dark = 0; dark < 2; dark++) {
        NSView *host = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 500, 300)];
        host.wantsLayer = YES;
        HgGlass g = hg_glass_make(liquid, HG_CLEAR, HG_TINT_PILL, dark, nil);
        [host addSubview:g.view];
        hg_glass_place(&g, NSMakeRect(40, 60, 300, HG_PILL_H), HG_PILL_R);
        assert(g.liquid == (liquid && cls != Nil));
        assert(NSEqualRects(g.view.frame, NSMakeRect(40, 60, 300, HG_PILL_H)) && NSEqualSizes(g.content.frame.size, g.view.frame.size));
        assert(g.content.layer.cornerRadius == HG_PILL_R);
        if (g.liquid) { // the system's rim and shadow, and none of ours
            assert([g.view isKindOfClass:cls] && [g.view valueForKey:@"contentView"] == g.content && g.shade == nil);
            assert([[g.view valueForKey:@"cornerRadius"] doubleValue] == HG_PILL_R && [[g.view valueForKey:@"style"] integerValue] == HG_CLEAR);
            assert([g.view valueForKey:@"tintColor"] != nil && g.content.layer.borderWidth == 0.5 && g.content.layer.borderColor != NULL && g.content.layer.backgroundColor == NULL);
        } else {
            NSVisualEffectView *v = (NSVisualEffectView *)g.view;
            assert(v.material == NSVisualEffectMaterialHUDWindow && v.blendingMode == NSVisualEffectBlendingModeBehindWindow && v.maskImage != nil);
            assert(g.content.layer.borderWidth == 0.5 && g.shade.superlayer == host.layer && g.shade.mask != nil);
        }
        hg_glass_place(&g, NSMakeRect(10, 10, 300, 200), HG_POP_R);
        assert(g.radius == HG_POP_R && [g.content.layer.cornerCurve isEqualToString:kCACornerCurveContinuous]);
        hg_enter(g.view, 0.94, -6.0);
    }
    // A property this system does not have is skipped, never thrown.
    NSView *plain = [[NSView alloc] initWithFrame:NSZeroRect];
    hg_set(plain, @"tintColor", NSColor.redColor);
}
// A picture of what `paint` draws in 100 x 100 points at 2x, with y down or up, and where its ink is.
static CGRect inked(BOOL down, void (^paint)(CGContextRef)) {
    enum { N = 200 };
    static uint8_t px[N * N * 4];
    memset(px, 0, sizeof px);
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef c = CGBitmapContextCreate(px, N, N, 8, N * 4, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    if (down) { CGContextTranslateCTM(c, 0.0, N); CGContextScaleCTM(c, 2.0, -2.0); }
    else CGContextScaleCTM(c, 2.0, 2.0);
    paint(c);
    CGContextRelease(c);
    int x0 = N, y0 = N, x1 = -1, y1 = -1;
    for (int y = 0; y < N; y++) for (int x = 0; x < N; x++) if (px[(y * N + x) * 4 + 3] > 40) { x0 = MIN(x0, x); x1 = MAX(x1, x); y0 = MIN(y0, y); y1 = MAX(y1, y); }
    return x1 < 0 ? CGRectNull : CGRectMake(x0 * 0.5, y0 * 0.5, (x1 + 1 - x0) * 0.5, (y1 + 1 - y0) * 0.5); // from the top left
}
static void test_symbols(void) {
    NSString *const names[] = { @"pencil", @"stop.fill", @"xmark", @"doc.on.doc", @"checkmark", @"chevron.down", @"magnifyingglass",
                                @"arrow.uturn.backward", @"exclamationmark.triangle.fill", @"no.such.symbol|xmark", @"no.such.symbol" };
    for (int i = 0; i < 11; i++) for (int down = 0; down < 2; down++) {
        NSString *name = names[i];
        CGRect r = inked(down, ^(CGContextRef c) { hg_draw_symbol(c, name, 13.0, NSFontWeightMedium, 50.0, 50.0, hg_white(1.0)); });
        assert(!CGRectIsNull(r) && fabs(CGRectGetMidX(r) - 50.0) <= 0.5 && fabs(CGRectGetMidY(r) - 50.0) <= 0.5); // optically centred
        assert(r.size.width > 3.0 && r.size.width < 22.0 && r.size.height > 3.0 && r.size.height < 22.0);
    }
    // Upright both ways: a chevron.down is wide at the top and comes to a point at the bottom.
    for (int down = 0; down < 2; down++) {
        CGRect top = inked(down, ^(CGContextRef c) {
            CGContextClipToRect(c, down ? CGRectMake(0, 0, 100, 48) : CGRectMake(0, 52, 100, 48));
            hg_draw_symbol(c, @"chevron.down", 24.0, NSFontWeightMedium, 50.0, 50.0, hg_white(1.0));
        });
        CGRect low = inked(down, ^(CGContextRef c) {
            CGContextClipToRect(c, down ? CGRectMake(0, 54, 100, 46) : CGRectMake(0, 0, 100, 46));
            hg_draw_symbol(c, @"chevron.down", 24.0, NSFontWeightMedium, 50.0, 50.0, hg_white(1.0));
        });
        assert(top.size.width > low.size.width * 1.5);
    }
    // A tick writes itself on from the left.
    CGRect whole = inked(YES, ^(CGContextRef c) { hg_draw_symbol(c, @"checkmark", 20.0, NSFontWeightBold, 50.0, 50.0, hg_white(1.0)); });
    CGRect half = inked(YES, ^(CGContextRef c) { hg_draw_symbol_part(c, @"checkmark", 20.0, NSFontWeightBold, 50.0, 50.0, 0.5, hg_white(1.0)); });
    assert(CGRectGetMinX(half) == CGRectGetMinX(whole) && CGRectGetMaxX(half) < CGRectGetMidX(whole) + 2.0);
    // Capitals are centred on the line a symbol is centred on, whichever way y runs.
    for (int down = 0; down < 2; down++) {
        CGRect r = inked(down, ^(CGContextRef c) { hg_text(c, @"HEX", HG_F_BODY, 20.0, 50.0, 60.0, 0, hg_white(1.0)); });
        assert(fabs(CGRectGetMidY(r) - 50.0) <= 0.75 && fabs(CGRectGetMidX(r) - 50.0) <= 0.75);
    }
}
static void test_controls(void) {
    CGRect r = CGRectMake(20, 20, 60, 32);
    CGRect rest = inked(YES, ^(CGContextRef c) { hg_draw_control(c, r, 16.0, HG_QUIET, (HgTouch){ 0 }, YES); });
    CGRect solid = inked(YES, ^(CGContextRef c) { hg_draw_control(c, r, 16.0, HG_SOLID, (HgTouch){ 0 }, YES); });
    CGRect on = inked(YES, ^(CGContextRef c) { hg_draw_control(c, r, 16.0, HG_QUIET, (HgTouch){ 0.0, 0.0, 1.0 }, YES); });
    assert(CGRectIsNull(rest) && CGRectEqualToRect(solid, r) && CGRectEqualToRect(on, r));
    CGRect chip = inked(YES, ^(CGContextRef c) { hg_draw_chip(c, r, 16.0, (HgTouch){ 1.0, 1.0, 0.0 }); });
    CGRect latched = inked(YES, ^(CGContextRef c) { hg_draw_chip(c, r, 16.0, (HgTouch){ 0.0, 0.0, 1.0 }); });
    CGRect primary = inked(YES, ^(CGContextRef c) { hg_draw_primary_fill(c, r, 16.0, 0.0, 0.0); });
    CGRect stop = inked(YES, ^(CGContextRef c) { hg_draw_stop_fill(c, r, 16.0, 0.2, 0.0); });
    assert(CGRectEqualToRect(chip, r) && CGRectEqualToRect(latched, r));
    assert(CGRectEqualToRect(primary, r) && CGRectEqualToRect(stop, r));
    assert(hg_inner_r(22.0, 6.0) == 16.0 && hg_inner_r(4.0, 6.0) == 0.0);
    // A pill's ends are half circles, and corners with room to spare are continuous.
    CGPathRef pill = hg_squircle(CGRectMake(0, 0, 100, 40), 20.0), box = hg_squircle(CGRectMake(0, 0, 200, 200), 20.0);
    assert(CGPathContainsPoint(pill, NULL, CGPointMake(20.0 - 14.0, 20.0 - 14.0), false) && !CGPathContainsPoint(pill, NULL, CGPointMake(20.0 - 14.4, 20.0 - 14.4), false));
    assert(CGPathContainsPoint(box, NULL, CGPointMake(34.0, 0.02), false) && !CGPathContainsPoint(box, NULL, CGPointMake(22.0, 0.02), false));
    CGPathRelease(pill);
    CGPathRelease(box);
    CALayer *l = hg_still([CALayer layer]);
    for (NSString *k in @[ @"opacity", @"position", @"contents", @"path" ]) assert(l.actions[k] == (id<CAAction>)NSNull.null);
    CASpringAnimation *s = hg_spring_to(@"transform", HG_C_ENTER, @0.0, @1.0);
    assert(s.duration > 0.2 && s.duration <= 1.2);
}
// What clicks land on: the panes over a view never take one, and are only as many as are shown.
static void test_panes(void) {
    HexRecHudView *v = [[HexRecHudView alloc] initWithFrame:NSMakeRect(0, 0, 640, 520)];
    v->_st.kind = RH_KIND_SETUP;
    v->_st.fps = 60;
    v->_st.flags = RH_FLAG_MIC_ON | RH_FLAG_SHOW_KEYS_TILE;
    v->_st.openMenu = RH_MENU_OPTIONS;
    [v viewWillDraw];
    assert(v.panes && [v hitTest:NSMakePoint(60, 120)] == v);
    assert(v.panes->glass[RH_PANE_PILL].view.hidden && !v.panes->glass[RH_PANE_CARD].view.hidden && !v.panes->glass[RH_PANE_MENU].view.hidden);
    const int want[] = { RH_HIT_MODE_0, RH_HIT_MODE_1, RH_HIT_MODE_2, RH_HIT_TILE_MIC, RH_HIT_TILE_SYS, RH_HIT_TILE_CAM, RH_HIT_TILE_CLICKS, RH_HIT_TILE_KEYS,
                         RH_HIT_TILE_OPTIONS, RH_HIT_ARROW_MIC, RH_HIT_ARROW_CAM, RH_HIT_RECORD, RH_HIT_MENU_ITEM_BASE, RH_HIT_MENU_ITEM_BASE + 5, RH_HIT_MENU_ITEM_BASE + 9 };
    for (size_t i = 0; i < sizeof want / sizeof *want; i++) {
        BOOL reached = NO; // the middle of each control is that control, and inside the glass it is drawn on
        for (int k = 0; k < v->_hits.count && !reached; k++) {
            CGPoint mid = CGPointMake(CGRectGetMidX(v->_hits.items[k].rect), CGRectGetMidY(v->_hits.items[k].rect));
            reached = v->_hits.items[k].tag == want[i] && rh_hits_test(&v->_hits, mid) == want[i] &&
                      CGRectContainsRect(want[i] < RH_HIT_MENU_ITEM_BASE ? v->_at[RH_PANE_CARD] : v->_at[RH_PANE_MENU], v->_hits.items[k].rect);
        }
        assert(reached);
    }
    v->_st.kind = RH_KIND_LIVE;
    [v viewWillDraw];
    assert(!v.panes->glass[RH_PANE_PILL].view.hidden && v.panes->glass[RH_PANE_CARD].view.hidden && v.panes->glass[RH_PANE_MENU].view.hidden);
    assert(NSWidth(v.panes->glass[RH_PANE_PILL].view.frame) == RH_LIVE_W && NSHeight(v.panes->glass[RH_PANE_PILL].view.frame) == RH_LIVE_CELL);
    assert(rh_hits_test(&v->_hits, CGPointMake(RH_SHADOW_PAD_X + 20.0, RH_SHADOW_PAD_TOP + 20.0)) == RH_HIT_LIVE_STOP);
    v->_st.discardConfirmLocal = YES;
    [v viewWillDraw];
    int seen = 0;
    for (int k = 0; k < v->_hits.count; k++) seen += v->_hits.items[k].tag == RH_HIT_LIVE_DISCARD || v->_hits.items[k].tag == RH_HIT_LIVE_KEEP;
    assert(seen == 2);
}// Every tool, and everything in the toolbar beside it, is on the piece of glass its button is drawn for.
static void test_shot_panes(void) {
    assert(SE_GLASS_COUNT <= HG_PANES_MAX);
    HexShotEditorView *v = (HexShotEditorView *)hex_snap_shot_editor(@"styles", YES);
    v->_st.snapshotMode = NO; v->_st.hasFile = YES;
    [v viewWillDraw];
    assert(v.glass && v->_layout.panel.origin.x > 0.0 && v->_layout.panel.origin.y > 0.0);
    const struct { int tag, plate; } want[] = {
        { SE_HIT_CLOSE, SE_PLATE_CLOSE }, { SE_HIT_MARKS_TOGGLE, SE_PLATE_MARKS_BTN }, { SE_HIT_TOOL_BASE, SE_PLATE_TOOLS },
        { SE_HIT_TOOL_BASE + SE_TOOL_COUNT - 1, SE_PLATE_TOOLS }, { SE_HIT_SAVE, SE_PLATE_SAVE }, { SE_HIT_SHORTCUTS, SE_PLATE_SHORTCUTS },
        { SE_HIT_TRASH, SE_PLATE_TRASH }, { SE_HIT_CLEAR, SE_PLATE_CLEAR }, { SE_HIT_ZOOM, SE_PLATE_ZOOM },
        { SE_HIT_UNDO, SE_PLATE_HISTORY }, { SE_HIT_REDO, SE_PLATE_HISTORY }, { SE_HIT_PIN, SE_PLATE_PIN }, { SE_HIT_SEND, SE_PLATE_SEND },
    };
    for (size_t i = 0; i < sizeof want / sizeof *want; i++) {
        NSView *pv = v.glass->glass[want[i].plate].view;
        BOOL on = NO;
        for (int k = 0; k < v->_hits.count && !on; k++) on = v->_hits.items[k].tag == want[i].tag && NSContainsRect(pv.frame, v->_hits.items[k].rect);
        assert(!pv.hidden && on);
    }
    for (int k = 0; k < v->_hits.count; k++) {
        int t = v->_hits.items[k].tag, p = (t >= SE_HIT_TOOL_BASE && t < SE_HIT_TOOL_BASE + SE_TOOL_COUNT) ? SE_PLATE_TOOLS
            : (t >= SE_HIT_PICKER_BASE && t <= SE_HIT_CROP_DONE) ? SE_PLATE_OPTIONS : -1;
        if (p >= 0) assert(NSContainsRect(v.glass->glass[p].view.frame, v->_hits.items[k].rect));
    }
    assert(v.glass->glass[SE_POPOVER].view.hidden);
    // The sliding pill is a layer on the tools' glass, whose content view runs y up; the buttons are drawn on a
    // pane that runs y down. Both must land on the same square, centred in the plate.
    NSView *tc = v.glass->glass[SE_PLATE_TOOLS].content;
    CGRect plate = v.glass->glass[SE_PLATE_TOOLS].view.frame, pill = v.toolPill.frame;
    assert(v.toolPill.superlayer == tc.layer && !tc.isFlipped && near(CGRectGetMidY(pill), plate.size.height * 0.5));
    for (int k = 0; k < v->_hits.count; k++) {
        if (v->_hits.items[k].tag != SE_HIT_TOOL_BASE + (int)v->_st.tool) continue;
        CGRect r = v->_hits.items[k].rect;
        assert(near(pill.origin.x, r.origin.x - plate.origin.x) && pill.size.width == r.size.width && pill.size.height == r.size.height);
        assert(near(CGRectGetMidY(r) - plate.origin.y, plate.size.height * 0.5));
    }
}

static const RhHit *hit_of(const RhHitList *h, int tag) {
    for (int k = 0; k < h->count; k++) if (h->items[k].tag == tag) return &h->items[k];
    return NULL;
}
// The setup card's geometry: one rhythm, concentric corners, equal columns however many toggles there are, and
// every menu sharing the card's top edge.
static void test_setup_layout(void) {
    assert(RH_SETUP_R == RH_CTRL_H * 0.5 + RH_PAD && RH_SETUP_H == RH_PAD + RH_CTRL_H + RH_ROW_GAP + RH_TOGGLE_ROW_H + RH_ROW_GAP + RH_CTRL_H + RH_PAD);
    for (int keys = 0; keys < 2; keys++) {
        RhState st = { 0 };
        st.kind = RH_KIND_SETUP; st.dark = YES;
        st.flags = RH_FLAG_MIC_ON | (keys ? RH_FLAG_SHOW_KEYS_TILE : 0);
        RhHitList h = { 0 };
        CGRect card = CGRectMake(30, 40, RH_SETUP_W, RH_SETUP_H);
        rh_draw_setup_panel(NULL, card, &st, &h);
        // The track's three segments: equal, on one line, inset by the card's padding on both sides.
        const RhHit *m0 = hit_of(&h, RH_HIT_MODE_0), *m1 = hit_of(&h, RH_HIT_MODE_1), *m2 = hit_of(&h, RH_HIT_MODE_2);
        assert(m0 && m1 && m2 && near(m0->rect.size.width, m1->rect.size.width) && near(m1->rect.size.width, m2->rect.size.width));
        assert(m0->rect.origin.y == m2->rect.origin.y && m0->rect.size.height == RH_CTRL_H && m0->rect.origin.y == card.origin.y + RH_PAD);
        assert(near(CGRectGetMinX(m0->rect) - RH_SEG_IN - card.origin.x, RH_PAD) && near(CGRectGetMaxX(card) - CGRectGetMaxX(m2->rect) - RH_SEG_IN, RH_PAD));
        // Toggles: equal columns edge to edge, no orphan, chevrons right under their own toggle.
        const int tiles[5] = { RH_HIT_TILE_MIC, RH_HIT_TILE_SYS, RH_HIT_TILE_CAM, RH_HIT_TILE_CLICKS, RH_HIT_TILE_KEYS };
        int n = keys ? 5 : 4;
        assert((hit_of(&h, RH_HIT_TILE_KEYS) != NULL) == (BOOL)keys);
        for (int i = 0; i < n; i++) {
            const RhHit *a = hit_of(&h, tiles[i]);
            assert(a && near(a->rect.size.width, (RH_SETUP_W - 2.0 * RH_PAD) / n) && a->rect.origin.y == card.origin.y + RH_TILE_Y);
            if (i) assert(near(CGRectGetMinX(a->rect), CGRectGetMaxX(hit_of(&h, tiles[i - 1])->rect)));
        }
        assert(near(CGRectGetMinX(hit_of(&h, tiles[0])->rect), card.origin.x + RH_PAD) && near(CGRectGetMaxX(hit_of(&h, tiles[n - 1])->rect), CGRectGetMaxX(card) - RH_PAD));
        for (int i = 0; i < 2; i++) {
            const RhHit *t = hit_of(&h, i ? RH_HIT_TILE_CAM : RH_HIT_TILE_MIC), *ar = hit_of(&h, i ? RH_HIT_ARROW_CAM : RH_HIT_ARROW_MIC);
            assert(ar && near(CGRectGetMidX(ar->rect), CGRectGetMidX(t->rect)) && CGRectGetMinY(ar->rect) >= CGRectGetMaxY(t->rect) - 2.0);
            assert(CGRectContainsRect(card, ar->rect));
        }
        // Options and Record: one height, one line, ending on the card's padding, the one gap between them.
        const RhHit *o = hit_of(&h, RH_HIT_TILE_OPTIONS), *r = hit_of(&h, RH_HIT_RECORD);
        assert(o && r && o->rect.size.height == RH_CTRL_H && r->rect.size.height == RH_CTRL_H && o->rect.origin.y == r->rect.origin.y);
        assert(near(CGRectGetMinX(o->rect), card.origin.x + RH_PAD) && near(CGRectGetMaxX(r->rect), CGRectGetMaxX(card) - RH_PAD));
        assert(near(CGRectGetMaxY(card) - CGRectGetMaxY(r->rect), RH_PAD) && near(CGRectGetMinX(r->rect) - CGRectGetMaxX(o->rect), 8.0));
        // Every menu opens beside the card on its top edge; Done sits 8 pt from the menu's corner both ways.
        for (int menu = RH_MENU_MIC; menu <= RH_MENU_OPTIONS; menu++) {
            st.openMenu = menu;
            CGRect mr = rh_menu_rect(&st, CGRectMake(0, 0, 900, 600), card, 3);
            assert(mr.origin.y == card.origin.y && near(mr.origin.x, CGRectGetMaxX(card) + RH_MENU_GAP));
            if (menu != RH_MENU_OPTIONS) continue;
            RhHitList mh = { 0 };
            rh_draw_menu(NULL, mr, &st, @[], -1, &mh);
            const RhHit *done = hit_of(&mh, RH_HIT_MENU_ITEM_BASE + 9), *rs = hit_of(&mh, RH_HIT_MENU_ITEM_BASE + 8);
            assert(done && rs && near(CGRectGetMaxX(mr) - CGRectGetMaxX(done->rect), 8.0) && near(CGRectGetMaxY(mr) - CGRectGetMaxY(done->rect), 8.0));
            assert(near(CGRectGetMinX(rs->rect) - mr.origin.x, 8.0) && rs->rect.origin.y == done->rect.origin.y);
        }
    }
    // Selection-anchored setup card & external dimension tag in HexRecHudView.
    CGRect stage = CGRectMake(0, 0, 1440, 900), vis = CGRectMake(0, 25, 1440, 819);
    RhState sel = { 0 };
    sel.kind = RH_KIND_SELECTION; sel.mode = RH_MODE_AREA;
    sel.hasSelRect = YES; sel.selRect = CGRectMake(400, 500, 60, 80);
    CGRect ext = rh_selection_external_tag(stage, &sel);
    assert(!CGRectIsNull(ext) && near(ext.origin.y, 500.0 - RH_TAG_INSET - RH_TAG_H));
    sel.cropMode = YES;
    assert(CGRectIsNull(rh_selection_external_tag(stage, &sel)));
    sel.cropMode = NO; sel.selRect = CGRectMake(400, 500, 500, 80);
    assert(CGRectIsNull(rh_selection_external_tag(stage, &sel)));
    sel.mode = RH_MODE_SCREEN;
    CGRect scrCard = rh_setup_placement_for(stage, vis, &sel, YES);
    assert(near(scrCard.origin.x, (1440.0 - RH_SETUP_W) * 0.5) && near(CGRectGetMaxY(scrCard), 25.0 + 819.0 - RH_PLACE_MARGIN));
}
// The live bar: stop and grip both on the centres of the end caps, tools evenly stepped, and the confirmation's
// buttons ending where the tools end.
static void test_live_layout(void) {
    RhState st = { 0 };
    st.kind = RH_KIND_LIVE; st.dark = YES;
    CGRect br = CGRectMake(10, 10, RH_LIVE_W, RH_LIVE_CELL);
    RhHitList h = { 0 };
    rh_draw_live_bar(NULL, br, &st, &h);
    const int tools[6] = { RH_HIT_LIVE_PAUSE, RH_HIT_LIVE_MIC, RH_HIT_LIVE_SYS, RH_HIT_LIVE_CAM, RH_HIT_LIVE_ANNOT, RH_HIT_LIVE_ASK_DISCARD };
    for (int i = 0; i < 6; i++) {
        const RhHit *a = hit_of(&h, tools[i]);
        assert(a && a->rect.size.width == HG_BTN && near(CGRectGetMidY(a->rect), CGRectGetMidY(br)));
        if (i) assert(near(a->rect.origin.x - hit_of(&h, tools[i - 1])->rect.origin.x, RH_LIVE_STEP));
    }
    const RhHit *grip = hit_of(&h, RH_HIT_LIVE_GRIP);
    assert(grip && near(CGRectGetMinX(grip->rect), CGRectGetMaxX(hit_of(&h, RH_HIT_LIVE_ASK_DISCARD)->rect)) && near(CGRectGetMaxX(grip->rect), CGRectGetMaxX(br)));
    assert(CGRectGetMaxX(br) - rh_live_tools_end(br) >= RH_LIVE_CELL * 0.5 + 4.0); // room for dots on the cap's centre
    st.discardConfirmLocal = YES;
    h.count = 0;
    rh_draw_live_bar(NULL, br, &st, &h);
    const RhHit *d = hit_of(&h, RH_HIT_LIVE_DISCARD), *k = hit_of(&h, RH_HIT_LIVE_KEEP);
    assert(d && k && near(CGRectGetMaxX(k->rect), rh_live_tools_end(br)) && near(k->rect.origin.x - CGRectGetMaxX(d->rect), RH_GAP));
    assert(d->rect.size.width >= hg_text_w(@"Discard", HG_F_BODY) + 24.0);
    assert(near(rh_processing_width() - RH_PROC_TEXT_X - hg_text_w(RH_PROC_TEXT, HG_F_BODY), RH_PROC_TRAIL));
}
@interface HexPickerBar (Test)
- (void)place;
@end
// The capture toolbar on real glass: buttons, the sliding pill and the seams share one coordinate space and one
// centre line, whichever way the content view runs.
static void test_picker_bar(void) {
    NSView *host = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 1200, 400)];
    host.wantsLayer = YES;
    HexPickerBar *bar = [[HexPickerBar alloc] initOn:host target:nil modeAction:NULL mic:NULL audio:NULL start:NULL cancel:NULL];
    for (int rec = 0; rec < 2; rec++) {
        [bar showMode:rec ? 3 : 0 mic:YES audio:NO];
        bar->width = hg_at(bar->width.to); // where the spring lands
        [bar drop];
        [bar place];
        NSView *c = bar->glass.content;
        assert(NSEqualRects(c.frame, NSMakeRect(0, 0, NSWidth(bar->glass.view.frame), NSHeight(bar->glass.view.frame))) && NSHeight(c.frame) == HG_PILL_H);
        assert(bar->pill.superlayer == c.layer && NSEqualRects(bar->pill.frame, bar->modes[rec ? 3 : 0].frame));
        NSMutableArray<HexPickerButton *> *row = [NSMutableArray arrayWithArray:bar->modes];
        if (rec) [row addObjectsFromArray:bar->extras];
        for (NSUInteger i = 0; i < row.count; i++) {
            HexPickerButton *b = row[i];
            assert(b.superview == c && !b.hidden && b.frame.origin.y == HG_INSET && b.frame.size.height == HG_BTN);
            assert(b.frame.size.width == ceil(b.frame.size.width) && b.frame.origin.x == round(b.frame.origin.x)); // whole points
            if (i && i != bar->modes.count) assert(NSMinX(b.frame) - NSMaxX(row[i - 1].frame) == 2.0);
        }
        for (HexPickerButton *b in bar->extras) assert(b.hidden == !rec);
        HexPickerButton *x = bar->cancel;
        assert(NSMaxX(x.frame) == NSWidth(c.frame) - HG_INSET && x.frame.origin.y == HG_INSET);
        // Each seam is centred on the line between its neighbours, and on the bar's own centre line.
        CALayer *s1 = bar->seams[1];
        assert(!s1.hidden && near(CGRectGetMidY(s1.frame), HG_PILL_H * 0.5));
        CGFloat before = NSMaxX(rec ? bar->extras.lastObject.frame : bar->modes.lastObject.frame);
        assert(fabs((CGRectGetMinX(s1.frame) - before) - (NSMinX(x.frame) - CGRectGetMaxX(s1.frame))) <= 1.0);
        if (rec) {
            CALayer *s0 = bar->seams[0];
            assert(!s0.hidden && fabs((CGRectGetMinX(s0.frame) - NSMaxX(bar->modes.lastObject.frame)) - (NSMinX(bar->extras[0].frame) - CGRectGetMaxX(s0.frame))) <= 1.0);
        }
    }
    // A labelled button's symbol is on the centre of its end cap.
    assert(HEX_PK_ICON_X == HG_BTN * 0.5 && [bar->modes[0] fit] == HEX_PK_TEXT_X + hg_text_w(@"Area", HG_F_BODY) + HEX_PK_TRAIL);
    [bar drop];
}
@interface HgFlipProbeBtn : NSButton { @public BOOL drew, down; CGFloat dpp; } @end
@implementation HgFlipProbeBtn
- (void)drawRect:(NSRect)r {
    (void)r;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    drew = YES; down = hg_y_down(ctx); dpp = hg_dpp(ctx);
}
@end
@interface HgFlipProbeView : NSView { @public BOOL flip, drew, down; CGFloat dpp; } @end
@implementation HgFlipProbeView
- (BOOL)isFlipped { return flip; }
- (void)drawRect:(NSRect)r {
    (void)r;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    drew = YES; down = hg_y_down(ctx); dpp = hg_dpp(ctx);
}
@end
// Live layer-backed views get an identity CTM during [layer display]; make sure text/symbols still read
// the real flip and Retina scale instead of drawing upside down at 1x.
static void test_layer_backed_flip(void) {
    [NSApplication sharedApplication];
    NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 200, 100)
                                              styleMask:NSWindowStyleMaskBorderless
                                                backing:NSBackingStoreBuffered defer:NO];
    w.contentView.wantsLayer = YES;
    HgFlipProbeBtn *b = [[HgFlipProbeBtn alloc] initWithFrame:NSMakeRect(0, 0, 80, 32)];
    b.wantsLayer = YES;
    HgFlipProbeView *vf = [[HgFlipProbeView alloc] initWithFrame:NSMakeRect(0, 40, 80, 32)];
    vf->flip = YES; vf.wantsLayer = YES;
    HgFlipProbeView *vu = [[HgFlipProbeView alloc] initWithFrame:NSMakeRect(90, 40, 80, 32)];
    vu->flip = NO; vu.wantsLayer = YES;
    [w.contentView addSubview:b];
    [w.contentView addSubview:vf];
    [w.contentView addSubview:vu];
    [b.layer display];
    [vf.layer display];
    [vu.layer display];
    CGFloat wantScale = fmax(1.0, round(w.backingScaleFactor));
    assert(b->drew && b->down == b.isFlipped && b->dpp == wantScale);
    assert(vf->drew && vf->down == YES && vf->dpp == wantScale);
    assert(vu->drew && vu->down == NO && vu->dpp == wantScale);
}
static void render_reticle_2x(uint8_t *buf, size_t pw, size_t ph, CGColorSpaceRef cs,
                              CGImageRef frozen, BOOL show_loupe, BOOL dragging) {
    memset(buf, 0, pw * ph * 4);
    CGContextRef ctx = CGBitmapContextCreate(buf, pw, ph, 8, pw * 4, cs,
                                             kCGBitmapByteOrder32Host | kCGImageAlphaPremultipliedFirst);
    assert(ctx != NULL);
    CGContextScaleCTM(ctx, 2.0, 2.0);
    CGRect b = CGRectMake(0.0, 0.0, (CGFloat)pw * 0.5, (CGFloat)ph * 0.5);
    CGRect cut = CGRectNull;
    NSString *badge = dragging ? hex_rt_area_selection(CGRectMake(80.0, 120.0, 120.0, 80.0), b, YES, &cut) : nil;
    BOOL hasCut = !CGRectIsNull(cut);
    hex_rt_draw_overlay(ctx, 0, b, 0.34, hasCut, cut, cut, cut, badge,
                        hasCut, dragging, YES, NO, NSMakePoint(200.0, 200.0), 2.0, frozen, show_loupe);
    CGContextRelease(ctx);
}
static void test_picker_reticle_loupe(void) {
    assert(!hex_rt_loupe_from_flags(0));
    assert(!hex_rt_loupe_from_flags(NSEventModifierFlagOption));
    assert(!hex_rt_loupe_from_flags(NSEventModifierFlagShift));
    assert(!hex_rt_loupe_from_flags(NSEventModifierFlagCommand));
    assert(hex_rt_loupe_from_flags(NSEventModifierFlagControl));
    assert(hex_rt_loupe_from_flags(NSEventModifierFlagControl | NSEventModifierFlagShift));

    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    const size_t pw = 1200, ph = 800, nbytes = pw * ph * 4;
    uint8_t *src = (uint8_t *)malloc(nbytes);
    uint8_t *no_frozen = (uint8_t *)malloc(nbytes);
    uint8_t *loupe_off = (uint8_t *)malloc(nbytes);
    uint8_t *loupe_on = (uint8_t *)malloc(nbytes);
    assert(cs && src && no_frozen && loupe_off && loupe_on);
    for (size_t y = 0; y < ph; y++) {
        for (size_t x = 0; x < pw; x++) {
            uint8_t *p = src + (y * pw + x) * 4;
            BOOL hi = ((x / 4) + (y / 4)) & 1;
            p[0] = hi ? 240 : 40; p[1] = hi ? 60 : 210; p[2] = hi ? 220 : 80; p[3] = 255;
        }
    }
    CGContextRef sctx = CGBitmapContextCreate(src, pw, ph, 8, pw * 4, cs,
                                              kCGBitmapByteOrder32Host | kCGImageAlphaPremultipliedFirst);
    CGImageRef frozen = CGBitmapContextCreateImage(sctx);
    CGContextRelease(sctx);
    assert(frozen != NULL);

    CGSize wide = CGSizeMake(600.0, 400.0), narrow = CGSizeMake(HEX_RT_LOUPE * 4.0, 400.0);
    assert(hex_rt_loupe_image(0, wide, frozen, NO) == NULL);
    assert(hex_rt_loupe_image(0, wide, frozen, YES) == frozen);
    assert(hex_rt_loupe_image(0, narrow, frozen, YES) == NULL);
    for (uint64_t m = 1; m <= 4; m++) assert(hex_rt_loupe_image(m, wide, frozen, YES) == NULL);

    for (int drag = 0; drag <= 1; drag++) {
        render_reticle_2x(no_frozen, pw, ph, cs, NULL, NO, drag != 0);
        render_reticle_2x(loupe_off, pw, ph, cs, frozen, NO, drag != 0);
        render_reticle_2x(loupe_on, pw, ph, cs, frozen, YES, drag != 0);
        // Without Control, the overlay is byte-identical to having no frozen image (zero loupe drawn).
        assert(memcmp(no_frozen, loupe_off, nbytes) == 0);
        // With Control held, the 104 pt (208 px) loupe draws tens of thousands of distinct pixels.
        size_t diff_px = 0;
        for (size_t i = 0; i < nbytes; i += 4) {
            if (memcmp(loupe_off + i, loupe_on + i, 4) != 0) diff_px++;
        }
        assert(diff_px > 10000);
    }

    CGImageRelease(frozen);
    CGColorSpaceRelease(cs);
    free(src); free(no_frozen); free(loupe_off); free(loupe_on);
}
@interface HexCountingLayer : CALayer {
@public
    int contentsWrites;
    int hiddenWrites;
}
@end
@implementation HexCountingLayer
- (void)setContents:(id)contents {
    contentsWrites++;
    [super setContents:contents];
}
- (void)setHidden:(BOOL)hidden {
    hiddenWrites++;
    [super setHidden:hidden];
}
@end
static void render_overlay_clipped_2x(uint8_t *buf, size_t pw, size_t ph, CGColorSpaceRef cs,
                                      uint64_t mode, BOOL dragging, BOOL has_sel, CGRect sel,
                                      NSPoint cursor, CGImageRef frozen, BOOL show_loupe, CGRect clip) {
    CGContextRef ctx = CGBitmapContextCreate(buf, pw, ph, 8, pw * 4, cs,
                                             kCGBitmapByteOrder32Host | kCGImageAlphaPremultipliedFirst);
    assert(ctx != NULL);
    CGContextScaleCTM(ctx, 2.0, 2.0);
    CGRect b = CGRectMake(0.0, 0.0, (CGFloat)pw * 0.5, (CGFloat)ph * 0.5);
    if (!CGRectIsNull(clip)) {
        CGContextClipToRect(ctx, clip);
        CGContextClearRect(ctx, clip);
    } else {
        CGContextClearRect(ctx, b);
    }
    CGRect cut = CGRectNull;
    NSString *badge = has_sel ? hex_rt_area_selection(sel, b, dragging, &cut) : nil;
    BOOL hasCut = !CGRectIsNull(cut);
    BOOL areaDrag = (mode == 0 || mode == 3 || mode == 4) && hasCut;
    hex_rt_draw_overlay(ctx, mode, b, 0.34, hasCut, cut, cut, cut, badge,
                        areaDrag, dragging, YES, NO, cursor, 2.0, frozen, show_loupe);
    CGContextRelease(ctx);
}
static void test_picker_frozen_layer_and_dirty_rect(void) {
    assert(hex_rt_show_frozen(0));
    assert(!hex_rt_show_frozen(1));
    assert(hex_rt_show_frozen(2));
    assert(!hex_rt_show_frozen(3));
    assert(hex_rt_show_frozen(4));

    NSView *overlay = [[NSView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 320.0, 200.0)];
    overlay.wantsLayer = YES;
    CALayer *layer = nil;
    NSView *root = hex_rt_make_frozen_host(overlay, &layer);
    assert(root != nil && layer != nil);
    assert(root.subviews.count == 2);
    NSView *frozenView = root.subviews[0];
    assert(root.subviews[1] == overlay);
    assert(frozenView.wantsLayer && frozenView.layer == layer);
    assert(!frozenView.isFlipped && !overlay.isFlipped);
    assert(!layer.geometryFlipped && !layer.contentsAreFlipped);
    assert([layer.contentsGravity isEqualToString:kCAGravityResize]);
    assert([layer.magnificationFilter isEqualToString:kCAFilterNearest]);
    assert([layer.minificationFilter isEqualToString:kCAFilterNearest]);
    assert(!layer.opaque && layer.hidden);
    assert(layer.actions[@"contents"] == (id)[NSNull null]);
    assert(layer.actions[@"hidden"] == (id)[NSNull null]);
    assert(layer.actions[@"bounds"] == (id)[NSNull null]);
    assert(layer.actions[@"position"] == (id)[NSNull null]);
    assert([root hitTest:NSMakePoint(100.0, 100.0)] == overlay);

    // 4x4 BGRA image: top half red, bottom half blue (CGBitmapContext row 0 is top of CGImage).
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    uint8_t tiny[4 * 4 * 4];
    for (size_t y = 0; y < 4; y++) {
        for (size_t x = 0; x < 4; x++) {
            uint8_t *p = tiny + (y * 4 + x) * 4;
            p[0] = (y < 2) ? 0 : 255;
            p[1] = 0;
            p[2] = (y < 2) ? 255 : 0;
            p[3] = 255;
        }
    }
    CGContextRef tctx = CGBitmapContextCreate(tiny, 4, 4, 8, 16, cs,
                                              kCGBitmapByteOrder32Host | kCGImageAlphaPremultipliedFirst);
    CGImageRef tinyImg = CGBitmapContextCreateImage(tctx);
    CGContextRelease(tctx);
    assert(tinyImg != NULL);

    // Verify CALayer.contents renders right-side up in an unflipped context (matches CGContextDrawImage).
    layer.frame = CGRectMake(0.0, 0.0, 4.0, 4.0);
    hex_rt_sync_frozen_layer(layer, tinyImg, YES);
    assert(layer.contents == (__bridge id)tinyImg && !layer.hidden);
    uint8_t rendered[4 * 4 * 4] = { 0 };
    CGContextRef rctx = CGBitmapContextCreate(rendered, 4, 4, 8, 16, cs,
                                              kCGBitmapByteOrder32Host | kCGImageAlphaPremultipliedFirst);
    [layer renderInContext:rctx];
    CGContextRelease(rctx);
    assert(rendered[2] > 200 && rendered[0] < 50);
    assert(rendered[(3 * 4) * 4 + 0] > 200 && rendered[(3 * 4) * 4 + 2] < 50);

    // Idempotent sync: repeated identical (img, show) pairs avoid redundant CA property writes.
    HexCountingLayer *cl = [HexCountingLayer layer];
    cl.hidden = YES;
    cl->contentsWrites = 0;
    cl->hiddenWrites = 0;
    hex_rt_sync_frozen_layer(cl, tinyImg, YES);
    assert(cl.contents == (__bridge id)tinyImg && !cl.hidden);
    assert(cl->contentsWrites == 1 && cl->hiddenWrites == 1);
    hex_rt_sync_frozen_layer(cl, tinyImg, YES);
    assert(cl->contentsWrites == 1 && cl->hiddenWrites == 1);
    hex_rt_sync_frozen_layer(cl, tinyImg, NO);
    assert(cl.contents == nil && cl.hidden);
    assert(cl->contentsWrites == 2 && cl->hiddenWrites == 2);
    hex_rt_sync_frozen_layer(cl, NULL, YES);
    assert(cl.contents == nil && cl.hidden);
    assert(cl->contentsWrites == 2 && cl->hiddenWrites == 2);

    // Release helper clears image and layer contents; detaches only when requested.
    CGImageRef owned = CGImageRetain(tinyImg);
    hex_rt_release_frozen(&owned, &layer, NO);
    assert(owned == NULL && layer != nil && layer.contents == nil && layer.hidden);
    owned = CGImageRetain(tinyImg);
    hex_rt_sync_frozen_layer(layer, owned, YES);
    hex_rt_release_frozen(&owned, &layer, YES);
    assert(owned == NULL && layer == nil && frozenView.layer.contents == nil && frozenView.layer.hidden);
    CGImageRelease(tinyImg);

    // Dirty-rect pixel equivalence against full redraws across modes, edges, loupe, and drags.
    CGRect big = CGRectMake(0.0, 0.0, 2560.0, 1440.0);
    CGRect small = hex_rt_cursor_dirty_rect(big, NSMakePoint(1280.0, 720.0), NO);
    assert(small.size.width * small.size.height < big.size.width * big.size.height * 0.05);

    const size_t pw = 1200, ph = 800, nbytes = pw * ph * 4;
    CGRect b = CGRectMake(0.0, 0.0, 600.0, 400.0);
    uint8_t *src = (uint8_t *)malloc(nbytes);
    uint8_t *inc = (uint8_t *)malloc(nbytes);
    uint8_t *ref = (uint8_t *)malloc(nbytes);
    assert(src && inc && ref);
    for (size_t i = 0; i < nbytes; i += 4) {
        src[i + 0] = (uint8_t)((i * 7) & 255);
        src[i + 1] = (uint8_t)((i * 13) & 255);
        src[i + 2] = (uint8_t)((i * 29) & 255);
        src[i + 3] = 255;
    }
    CGContextRef sctx = CGBitmapContextCreate(src, pw, ph, 8, pw * 4, cs,
                                              kCGBitmapByteOrder32Host | kCGImageAlphaPremultipliedFirst);
    CGImageRef frozen = CGBitmapContextCreateImage(sctx);
    CGContextRelease(sctx);
    assert(frozen != NULL);

    NSPoint pts[4] = {
        NSMakePoint(300.0, 200.0),
        NSMakePoint(324.0, 218.0),
        NSMakePoint(6.0, 6.0),
        NSMakePoint(594.0, 394.0),
    };
    uint64_t modes[4] = { 0, 1, 3, 4 };
    for (int mi = 0; mi < 4; mi++) {
        uint64_t m = modes[mi];
        for (int li = 0; li <= (m == 0 ? 1 : 0); li++) {
            BOOL loupe = (li == 1);
            render_overlay_clipped_2x(inc, pw, ph, cs, m, NO, NO, CGRectZero, pts[0], frozen, loupe, CGRectNull);
            for (int pi = 1; pi < 4; pi++) {
                CGRect dirty = CGRectUnion(hex_rt_cursor_dirty_rect(b, pts[pi - 1], loupe),
                                           hex_rt_cursor_dirty_rect(b, pts[pi], loupe));
                render_overlay_clipped_2x(inc, pw, ph, cs, m, NO, NO, CGRectZero, pts[pi], frozen, loupe, dirty);
                render_overlay_clipped_2x(ref, pw, ph, cs, m, NO, NO, CGRectZero, pts[pi], frozen, loupe, CGRectNull);
                assert(memcmp(inc, ref, nbytes) == 0);
            }
        }
    }

    // Drag growing then shrinking (with and without loupe).
    CGRect sels[3] = {
        CGRectMake(120.0, 100.0, 80.0, 60.0),
        CGRectMake(120.0, 100.0, 220.0, 150.0),
        CGRectMake(120.0, 100.0, 40.0, 30.0),
    };
    NSPoint dpts[3] = {
        NSMakePoint(200.0, 160.0),
        NSMakePoint(340.0, 250.0),
        NSMakePoint(160.0, 130.0),
    };
    for (int li = 0; li <= 1; li++) {
        BOOL loupe = (li == 1);
        render_overlay_clipped_2x(inc, pw, ph, cs, 0, YES, YES, sels[0], dpts[0], frozen, loupe, CGRectNull);
        for (int si = 1; si < 3; si++) {
            CGRect dirty = hex_rt_drag_dirty_rect(b, YES, sels[si - 1], dpts[si - 1],
                                                  YES, sels[si], dpts[si], loupe);
            render_overlay_clipped_2x(inc, pw, ph, cs, 0, YES, YES, sels[si], dpts[si], frozen, loupe, dirty);
            render_overlay_clipped_2x(ref, pw, ph, cs, 0, YES, YES, sels[si], dpts[si], frozen, loupe, CGRectNull);
            assert(memcmp(inc, ref, nbytes) == 0);
        }
    }

    // over_clear (kCGBlendModeCopy) must match source-over on a cleared buffer: exact with no
    // cutout, and within 1/255 rounding on anti-aliased fractional and squircle cutout edges.
    for (int ci = 0; ci < 3; ci++) {
        uint64_t m = (ci == 2) ? 1 : 0;
        BOOL hasCut = (ci > 0);
        CGRect cut = hasCut ? CGRectMake(91.25, 73.5, 183.5, 121.25) : CGRectNull;
        for (int oc = 0; oc <= 1; oc++) {
            uint8_t *dst = oc ? inc : ref;
            memset(dst, 0, nbytes);
            CGContextRef c = CGBitmapContextCreate(dst, pw, ph, 8, pw * 4, cs,
                                                   kCGBitmapByteOrder32Host | kCGImageAlphaPremultipliedFirst);
            CGContextScaleCTM(c, 2.0, 2.0);
            hex_rt_draw_overlay_ex(c, m, b, 0.34, oc != 0, hasCut, cut, cut, cut,
                                   hasCut ? @"184 × 121" : nil, (m == 0) && hasCut, hasCut,
                                   YES, NO, NSMakePoint(275.0, 195.0), NSMakePoint(91.25, 73.5), 2.0, frozen, NO);
            CGContextRelease(c);
        }
        int maxDiff = 0;
        for (size_t i = 0; i < nbytes; i++) {
            int d = abs((int)inc[i] - (int)ref[i]);
            if (d > maxDiff) maxDiff = d;
        }
        assert(maxDiff <= (hasCut ? 1 : 0));
    }

    CGImageRelease(frozen);
    CGColorSpaceRelease(cs);
    free(src);
    free(inc);
    free(ref);
}
static void test_hud_glass_slots(void) {
    // Invalid slots, invalid styles, and missing HUD window fail closed without crashing.
    assert(hex_mac_hud_set_glass_slot(HexGlassCount, 0, 0, 100, 40, 20, 1.0f, 0, 0.2f, 0, 0, 0, 0, 0) == 0);
    assert(hex_mac_hud_set_glass_slot(0, 0, 0, 100, 40, 20, 1.0f, 2, 0.2f, 0, 0, 0, 0, 0) == 0);
    assert(hex_mac_hud_set_glass_slot(0, 10, 10, 100, 40, 20, 1.0f, HG_CLEAR, 0.46f, 0, 0, 0, 0, 0) == 0);
    assert(hex_mac_hud_set_glass_pills(10, 10, 100, 40, 20, 1.0f, 0, 0, 0, 0, 0, 0) == 0);
    assert(hex_mac_hud_set_alpha(0.5f) == 0);
    assert(hex_mac_hud_poll_hover(0, 0, 100, 40, 20, 1, NULL, 0) == 0);
    float xy[3] = { 9.0f, 9.0f, 9.0f };
    assert(hex_mac_hud_poll_hover(0, 0, 100, 40, 20, 1, xy, 1) == 0);
    assert(hex_mac_hud_poll_hover(0, 0, 100, 40, 20, 1, xy, 3) == 0);
    assert(xy[0] == -1.0f && xy[1] == -1.0f && xy[2] == 0.0f);

    // Preset index clamps out-of-range values to 0.
    assert(hex_mac_hud_set_glass_style(99) == 1);
    assert(atomic_load_explicit(&g_hud_glass_preset, memory_order_acquire) == 0u);
    assert(hex_mac_hud_set_glass_style(2) == 1);
    assert(atomic_load_explicit(&g_hud_glass_preset, memory_order_acquire) == 2u);

    // Direct slot updates on a headless view tree (no window opened).
    bool changed = false;
    NSView *root = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 500, 200)];
    root.wantsLayer = YES;
    assert(!update_glass(nil, 0, 10, 20, 120, 40, 20, 1.0f, HG_CLEAR, 0.46f, 0, 0, 0, 0, 0, &changed));
    assert(!update_glass(root, HexGlassCount, 10, 20, 120, 40, 20, 1.0f, HG_CLEAR, 0.46f, 0, 0, 0, 0, 0, &changed));
    assert(!update_glass(root, 0, 10, 20, 120, 40, 20, 1.0f, HG_CLEAR, 0.46f, 0, 0, 0, 0, 0, &changed));
    (void)hex_make_hud_glass(NSMakeRect(0, 0, 80, 32), 0.2f, HG_CLEAR, NULL);

    NSView *metal = [[NSView alloc] initWithFrame:root.bounds];
    [root addSubview:metal];
    Class cls = NSClassFromString(@"NSGlassEffectView");
    changed = false;
    bool ok = update_glass(root, 0, 10, 20, 120, 40, 20, 0.8f, HG_CLEAR, 0.46f, 0, 0, 0, 0, 0, &changed);
    if (cls != Nil) {
        assert(ok && changed);
        NSView *first = hud_glass[0].view;
        assert(first != nil && [first isKindOfClass:cls]);
        assert(root.subviews.firstObject == first && root.subviews.lastObject == metal);
        assert([first valueForKey:@"contentView"] == hud_glass[0].rim);
        assert(hud_glass[0].rim.layer.borderWidth == 0.0);
        assert([hud_glass[0].rim.layer.cornerCurve isEqualToString:kCACornerCurveContinuous]);
        assert(NSEqualRects(first.frame, NSMakeRect(10, 140, 120, 40)));
        assert(fabs(first.alphaValue - 0.8) < 0.001);
        assert([[first valueForKey:@"style"] integerValue] == HG_CLEAR);
        assert([first valueForKey:@"tintColor"] != nil);
        assert([[first valueForKey:@"cornerRadius"] doubleValue] == 20.0);

        // Identical frame is a no-op and reuses the existing glass view.
        changed = false;
        assert(update_glass(root, 0, 10, 20, 120, 40, 20, 0.8f, HG_CLEAR, 0.46f, 0, 0, 0, 0, 0, &changed));
        assert(!changed && hud_glass[0].view == first);

        // Material, border, and inset updates reuse the same slot view via hg_set.
        changed = false;
        assert(update_glass(root, 0, 10, 20, 120, 40, 20, 0.8f, HG_FROSTED, 0.0f, 1.0f, 0.5f, 2.0f, 0.25f, 0xFFFFFF, &changed));
        assert(changed && hud_glass[0].view == first);
        assert([[first valueForKey:@"style"] integerValue] == HG_FROSTED);
        assert([first valueForKey:@"tintColor"] == nil);
        assert(hud_glass[0].rim.layer.borderWidth == 1.0);
        assert(hud_glass[0].inset != nil && !hud_glass[0].inset.hidden);
        assert(hud_glass[0].inset.cornerRadius == 18.0);

        // Hiding flips hidden once and becomes a no-op on repeat.
        changed = false;
        assert(update_glass(root, 0, 10, 20, 120, 40, 20, 0.0f, HG_FROSTED, 0.0f, 0, 0, 0, 0, 0, &changed));
        assert(changed && first.hidden && hud_glass[0].hidden);
        changed = false;
        assert(update_glass(root, 0, 10, 20, 120, 40, 20, 0.0f, HG_FROSTED, 0.0f, 0, 0, 0, 0, 0, &changed));
        assert(!changed);
    } else {
        assert(!ok && hud_glass[0].view == nil);
    }
    [hud_glass[0].view removeFromSuperview];
    hud_glass[0] = (HexGlassSlot){ 0 };
}
#import "picker_ocr_tests.h"
int main(void) {
    @autoreleasepool {
        test_voice();
        test_glass();
        test_hud_glass_slots();
        test_symbols();
        test_layer_backed_flip();
        test_controls();
        test_panes();
        test_shot_panes();
        test_setup_layout();
        test_live_layout();
        test_picker_bar();
        test_picker_reticle_loupe();
        test_picker_frozen_layer_and_dirty_rect();
        test_picker_ocr_tag_overlay();
        printf("ok: glass_kit_tests (voice, glass, hud_slots, symbols, flip, controls, panes, setup, live, picker, reticle, frozen_layer)\n");
    }
    return 0;
}
