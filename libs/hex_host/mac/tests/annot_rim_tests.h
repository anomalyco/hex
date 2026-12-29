// Headless tests for the light on the Annotate island's rim (hex_glass_rim.h): where it goes on synthetic time, and
// what the app's own shader makes of it. Pictures are rendered straight into textures, so nothing is ever on a screen.
#ifndef HEX_ANNOT_RIM_TESTS_H
#define HEX_ANNOT_RIM_TESTS_H

static int rim_run(HexRimMotion *m, HexRimAim aim, double secs) {
    int going = HEX_RIM_STILL;
    for (int i = (int)lround(secs * 120.0); i > 0; i--) going = hex_rim_step(m, aim, FRAME);
    return going;
}
static BOOL same_light(HexGlassRimState a, HexGlassRimState b) { return memcmp(&a, &b, sizeof a) == 0; }

static void test_the_light_runs_and_lands(void) {
    const HexRimAim listen = { .sanguine = true, .breathe = 1.0f }, work = { .sanguine = true, .orbit = true }, done = { 0 };
    // Off with a flash, round the rim and home to 9 o'clock without swinging back.
    HexRimMotion m;
    hex_rim_launch(&m);
    double last = m.angle, brightest = 0.0;
    int n = 0;
    while (hex_rim_step(&m, listen, FRAME) == HEX_RIM_MOVES) {
        assert(++n < 240 && (m.angle >= last || m.angle == 0.0));
        last = m.angle;
        brightest = fmax(brightest, hex_rim_state(&m).pulse);
    }
    assert(n > 30 && brightest > 0.9 && m.dock == 1.0 && hex_rim_state(&m).phase == 0.0f);
    // In silence it breathes, and a voice lifts it well over that.
    double low = 1.0, high = 0.0;
    for (int i = 0; i < 240; i++) {
        assert(hex_rim_step(&m, listen, FRAME) == HEX_RIM_BREATHES);
        low = fmin(low, hex_rim_state(&m).voice);
        high = fmax(high, hex_rim_state(&m).voice);
    }
    assert(low > 0.07 && low < 0.12 && high > 0.18 && high < 0.23);
    HexRimAim speak = listen;
    speak.level = 0.8;
    assert(rim_run(&m, speak, 0.05) == HEX_RIM_MOVES && hex_rim_state(&m).pulse > 0.6f);
    rim_run(&m, speak, 0.4);
    assert(hex_rim_state(&m).voice > 0.7f);

    // Working, it leaves the dock and keeps going round, clockwise, brighter and deeper than at rest.
    rim_run(&m, work, 1.5);
    HexGlassRimState s = hex_rim_state(&m);
    assert(s.dock_t == 0.0f && s.strength > 1.29f && s.zoom > 1.21f && s.voice >= 0.79f);
    double turned = 0.0;
    for (int i = 0; i < 120; i++) {
        double was = m.angle;
        assert(hex_rim_step(&m, work, FRAME) == HEX_RIM_MOVES);
        double by = m.angle - was;
        turned += by < 0.0 ? by + HEX_RIM_TURN : by;
    }
    assert(turned > 5.0 && turned < 9.0); // about a turn a second

    // Done, it lands wherever it was let go and cools to clear glass, and then it is exactly still.
    for (double at = 0.0; at < HEX_RIM_TURN; at += 0.4) {
        HexRimMotion go = m;
        go.angle = at;
        double was = at;
        for (n = 0; hex_rim_step(&go, done, FRAME) != HEX_RIM_STILL; n++) {
            assert(n < 240 && (go.angle >= was - 1e-9 || go.angle == 0.0));
            was = go.angle;
        }
        assert(n > 60);
        s = hex_rim_state(&go);
        assert(s.sanguine_w == 0.0f && s.dock_t == 1.0f && s.voice == 0.0f && s.sent_w == 0.0f);
        rim_run(&go, done, 1.0);
        assert(same_light(s, hex_rim_state(&go)));
    }
    // Sent: a beat, a rise, a hold, and gone.
    m = hex_rim_at_rest(false);
    hex_rim_sent(&m);
    assert(rim_run(&m, done, 0.05) == HEX_RIM_MOVES && hex_rim_state(&m).sent_w == 0.0f);
    rim_run(&m, done, 0.22);
    assert(hex_rim_state(&m).sent_w > 0.99f && hex_rim_state(&m).sent_voice == 0.42f);
    assert(rim_run(&m, done, 2.4) == HEX_RIM_STILL && hex_rim_state(&m).sent_w == 0.0f);

    // Reduce Motion: it never leaves 9 o'clock, and only fades.
    m = hex_rim_at_rest(false);
    for (int k = 0; k < 2; k++) {
        HexRimAim calm = k ? work : speak;
        calm.still = true;
        for (int i = 0; i < 240; i++) {
            hex_rim_step(&m, calm, FRAME);
            s = hex_rim_state(&m);
            assert(s.dock_t == 1.0f && s.phase == 0.0f && s.pulse == 0.0f && s.strength == 1.0f);
        }
        assert(s.sanguine_w == 1.0f && s.voice == 0.22f && hex_rim_step(&m, calm, FRAME) == HEX_RIM_STILL);
    }

    // Float breathe: 0.5 swells less than 1.0, and 0.0 settles to HEX_RIM_STILL at a steady 0.15 floor.
    m = hex_rim_at_rest(true);
    HexRimAim half = { .sanguine = true, .breathe = 0.5f };
    rim_run(&m, half, 1.0);
    double hLow = 1.0, hHigh = 0.0;
    for (int i = 0; i < 240; i++) {
        assert(hex_rim_step(&m, half, FRAME) == HEX_RIM_BREATHES);
        hLow = fmin(hLow, hex_rim_state(&m).voice);
        hHigh = fmax(hHigh, hex_rim_state(&m).voice);
    }
    assert((hHigh - hLow) > 0.02 && (hHigh - hLow) < (high - low) * 0.75);
    HexRimAim quiet = { .sanguine = true, .breathe = 0.0f };
    assert(rim_run(&m, quiet, 2.0) == HEX_RIM_STILL);
    s = hex_rim_state(&m);
    assert(fabsf(s.voice - 0.15f) < 0.002f && s.sanguine_w == 1.0f);
    rim_run(&m, quiet, 1.0);
    assert(same_light(s, hex_rim_state(&m)));

    // Amber (paused): Sanguine cools in ~0.42 s critical, amber_w rises to 1, and then the rim is still.
    HexRimAim paused = { .amber = true };
    int pn = 0;
    while (hex_rim_step(&m, paused, FRAME) != HEX_RIM_STILL) {
        assert(++pn < 180);
    }
    assert(pn > 20 && pn < 120);
    s = hex_rim_state(&m);
    assert(s.sanguine_w == 0.0f && s.amber_w == 1.0f && s.dock_t == 1.0f);
    rim_run(&m, paused, 1.0);
    assert(same_light(s, hex_rim_state(&m)));
}
static void test_it_leaves_as_a_pill_first(void) {
    for (int open = 0; open < 2; open++) {
        HexAnnotCapsuleView *cv = shown(AC_SAVED);
        if (open) {
            open_list(cv, YES);
            run(cv, 1.2);
            open_list(cv, NO);
        }
        double w = cv->stage.w.x, h = cv->stage.h.x;
        [cv clear];
        ac_stage_leave(&cv->stage);
        double pill = 0.0;
        for (int f = 1; !ac_stage_gone(&cv->stage); f++) {
            smooth(cv);
            assert(f < 60);
            assert(cv->stage.h.x <= cv->stage.w.x); // never a tall square
            if (cv->stage.h.x > AC_H * 1.15) assert(cv->stage.h.x / h < cv->stage.w.x / w); // height goes first
            if (f <= 8) assert(cv->stage.alpha.x == 1.0); // whole for its first 70 ms
            if (f == 14) assert(cv->stage.alpha.x < 0.9);
            if (cv->stage.h.x < AC_H * 1.15 && pill == 0.0) pill = cv->stage.w.x;
            assert(cv->shell->radius <= fmin(NSWidth([cv shellRect]), NSHeight([cv shellRect])) * 0.5 + 1e-9);
        }
        assert(pill > (open ? 90.0 : 200.0) && cv->stage.w.x < 60.0);
    }
}

// ---- The app's shader, on whatever GPU there is ----
static id<MTLTexture> canvas(CGFloat w, CGFloat h) {
    id<MTLDevice> gpu = MTLCreateSystemDefaultDevice();
    if (!gpu.hasUnifiedMemory) return nil; // or it could not be read back so simply
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm_sRGB
                                                                                 width:(NSUInteger)ceil(w * 2.0) height:(NSUInteger)ceil(h * 2.0) mipmapped:NO];
    d.usage = MTLTextureUsageRenderTarget;
    d.storageMode = MTLStorageModeShared;
    return [gpu newTextureWithDescriptor:d];
}
typedef struct {
    double r, g, b, a;
} Glow;
// The mean of `box`, in points from the glass's top left corner.
static Glow glow(id<MTLTexture> t, CGRect box) {
    size_t x = (size_t)(box.origin.x * 2.0), y = (size_t)(box.origin.y * 2.0), w = (size_t)(box.size.width * 2.0), h = (size_t)(box.size.height * 2.0);
    assert(x + w <= t.width && y + h <= t.height);
    uint8_t *px = (uint8_t *)calloc(w * h, 4);
    assert(px);
    [t getBytes:px bytesPerRow:w * 4 fromRegion:MTLRegionMake2D(x, y, w, h) mipmapLevel:0];
    Glow sum = { 0 };
    for (size_t i = 0; i < w * h; i++) {
        const uint8_t *p = px + i * 4;
        assert(p[3] + 1 >= MAX(p[0], MAX(p[1], p[2]))); // enough alpha to carry its light, give or take rounding
        sum.b += p[0];
        sum.g += p[1];
        sum.r += p[2];
        sum.a += p[3];
    }
    free(px);
    double n = (double)(w * h);
    return (Glow){ sum.r / n, sum.g / n, sum.b / n, sum.a / n };
}
static double red(Glow g) { return g.r - fmax(g.g, g.b); }
static HexAnnotCapsuleView *lit(NSInteger mode) {
    HexAnnotCapsuleView *cv = make_capsule();
    [cv->shell useGlass:YES on:cv];
    assert(cv->shell->metalRim);
    ac_stage_enter(&cv->stage);
    set_mode(cv, mode, NO);
    run(cv, 1.6);
    return cv;
}
static id<MTLTexture> picture(HexAnnotCapsuleView *cv) {
    NSRect r = [cv shellRect];
    id<MTLTexture> t = canvas(NSWidth(r), NSHeight(r));
    assert([cv->shell->metalRim renderState:cv->shell->light intoTexture:t]);
    return t;
}
static void test_the_light_says_what_it_is_doing(void) {
    if (!canvas(8.0, 8.0)) {
        printf("skipped: no GPU to draw the glass rim on\n");
        return;
    }
    // Nothing to compile is no light at all, and the island keeps its hairline.
    hex_glass_rim_set_shader_path(@"libs/hex_host/mac/hex_host.h");
    assert([HexGlassRim make] == nil);
    hex_glass_rim_set_shader_path(@"shaders/hex_hud.metal");
    assert([HexGlassRim make] != nil);

    // Listening: crimson at 9 o'clock, breathing. The words are over the light, and the light over the smoke.
    HexAnnotCapsuleView *cv = lit(AC_REC);
    HexAnnotShell *shell = cv->shell;
    CALayer *ground = shell->glass.content.layer, *light = shell->metalRim.layer;
    assert(light.superlayer == ground && shell->ink.superlayer == ground && light.zPosition < shell->ink.zPosition);
    assert(shell->rim.superlayer == nil && ground.borderWidth == 0.0);
    assert(!ground.masksToBounds);
    assert(shell->ink.backgroundColor == NULL);
    assert(shell->metalRim.drawn == 0 && light.hidden); // not in a window
    assert_still(light);
    assert(run(cv, FRAME) == AC_FRAMES_LOOP && [cv elem:AC_EL_CLOCK] && ![cv elem:AC_EL_BADGE]);
    CGFloat w = NSWidth([cv shellRect]);
    const CGRect left = CGRectMake(0, 6, 8, 32), right = CGRectMake(w - 8, 6, 8, 32), middle = CGRectMake(w * 0.5 - 20, 16, 40, 12);
    id<MTLTexture> t = picture(cv);
    double quiet = red(glow(t, left));
    assert(quiet > 12.0 && quiet > red(glow(t, right)) * 4.0 && glow(t, middle).a < 1.0);
    assert(glow(t, CGRectMake(w * 0.5, 0, 20, 1)).a > 60.0); // the dark line where the glass ends is all there
    for (int i = 0; i < 30; i++) {
        hg_meter_feed(&cv->meter, 0.05);
        run(cv, FRAME);
    }
    assert(red(glow(picture(cv), left)) > quiet * 1.4);

    // Working: only words, and the light goes all the way round.
    set_mode(cv, AC_PROCESSING, YES);
    run(cv, 1.0);
    assert(cv->groups.count == 1 && cv->groups[0]->elems.count == 1 && cv->groups[0]->elems[0]->el == AC_EL_TITLE);
    w = NSWidth([cv shellRect]);
    int seen = 0;
    for (int f = 0; f < 40; f++) {
        assert(run(cv, 3.0 * FRAME) == AC_FRAMES_METER);
        t = picture(cv);
        double l = red(glow(t, CGRectMake(0, 6, 8, 32))), r = red(glow(t, CGRectMake(w - 8, 6, 8, 32)));
        seen |= l > r * 2.0 ? 1 : r > l * 2.0 ? 2 : 0;
    }
    assert(seen == 3);

    // Done: clear glass, and then not another frame.
    set_mode(cv, AC_SAVED, YES);
    run(cv, 0.3);
    assert(shell->light.sanguine_w > 0.1f && shell->light.sanguine_w < 0.95f);
    int n = 0;
    while (run(cv, FRAME) != AC_FRAMES_NONE) assert(++n < 240);
    HexGlassRimState rest = shell->light;
    run(cv, 1.0);
    assert(rest.sanguine_w == 0.0f && same_light(rest, shell->light));
    w = NSWidth([cv shellRect]);
    t = picture(cv);
    assert(fabs(red(glow(t, CGRectMake(0, 0, 22, 44)))) < 1.0 && glow(t, CGRectMake(0, 0, w, 44)).r > 0.5);
    open_list(cv, YES);
    for (n = 0; run(cv, FRAME) != AC_FRAMES_NONE; n++) assert(n < 240);

    // Sent: green, and then calm again.
    open_list(cv, NO);
    set_mode(cv, AC_SENT, YES);
    run(cv, 0.3);
    Glow kiss = glow(picture(cv), left);
    assert(kiss.g > kiss.r * 1.5 && kiss.g > 12.0);
    for (n = 0; run(cv, FRAME) != AC_FRAMES_NONE; n++) assert(n < 360);
    assert(shell->light.sent_w == 0.0f);

    // Leaving, it glows once more.
    [cv clear];
    ac_stage_leave(&cv->stage);
    run(cv, 0.15);
    assert(shell->light.sanguine_w > 0.8f && shell->light.voice > 0.3f);

    // Reduce Motion: a steady light at 9 o'clock, and the arc turning in its badge.
    cv = make_capsule();
    [cv->shell useGlass:YES on:cv];
    cv->stage.reduced = true;
    ac_stage_enter(&cv->stage);
    set_mode(cv, AC_REC, NO);
    assert(run(cv, 1.5) == AC_FRAMES_NONE && cv->shell->light.dock_t == 1.0f && cv->shell->light.sanguine_w == 1.0f);
    set_mode(cv, AC_PROCESSING, YES);
    assert(run(cv, 1.5) == AC_FRAMES_NONE && cv->shell->light.dock_t == 1.0f && [cv elem:AC_EL_BADGE] != nil);
}
static void test_the_light_fits_any_glass_and_is_drawn_once(void) {
    HexGlassRim *rim = nil;
    @autoreleasepool { rim = canvas(8.0, 8.0) ? [HexGlassRim make] : nil; }
    if (!rim) return;
    // A tall sheet: docked, going round, and both at once with everything on. Not a number is a black hole in it.
    const HexGlassRimState base = { .width = 360, .height = 280, .radius = 22, .dpp = 2, .sanguine_w = 1, .strength = 1, .zoom = 1, .voice = 0.6f, .pulse = 0.4f, .dock_t = 1 };
    id<MTLTexture> t = canvas(360.0, 280.0);
    for (int i = 0; i < 10; i++) {
        HexGlassRimState s = base;
        if (i) s.dock_t = i == 9 ? 0.5f : 0.0f;
        s.phase = (float)(i * 0.7);
        if (i == 9) s.sanguine_w = s.sent_w = s.sent_voice = 0.5f;
        assert([rim renderState:s intoTexture:t]);
        assert(glow(t, CGRectMake(0, 0, 360, 280)).a > 0.4 && glow(t, CGRectMake(120, 100, 120, 80)).a < 1.0);
        for (CGFloat x = 40.0; x < 320.0; x += 8.0) {
            assert(glow(t, CGRectMake(x, 0, 8, 1)).a > 30.0 && glow(t, CGRectMake(x, 279, 8, 1)).a > 30.0); // whole all the way along
        }
        for (CGFloat y = 40.0; y < 240.0; y += 8.0) assert(glow(t, CGRectMake(0, y, 1, 8)).a > 30.0 && glow(t, CGRectMake(359, y, 1, 8)).a > 30.0);
        assert(glow(t, CGRectMake(0, 0, 2, 2)).a == 0.0 && glow(t, CGRectMake(358, 278, 2, 2)).a == 0.0);
        if (i == 0) assert(red(glow(t, CGRectMake(0, 0, 40, 40))) > red(glow(t, CGRectMake(320, 0, 40, 40))) * 3.0);
    }

    // Amber sits docked on the left and is warmer than clear glass; reach_from/reach_to keeps Sanguine with the header.
    {
        id<MTLTexture> pt = canvas(160.0, 36.0);
        HexGlassRimState amb = { .width = 160, .height = 36, .radius = 18, .dpp = 2, .strength = 1, .zoom = 1, .dock_t = 1, .amber_w = 1 };
        assert([rim renderState:amb intoTexture:pt]);
        Glow al = glow(pt, CGRectMake(0, 4, 10, 28));
        Glow ar = glow(pt, CGRectMake(150, 4, 10, 28));
        assert(al.r > al.g && al.g > al.b && (al.r - al.b) > (ar.r - ar.b) * 3.0);

        id<MTLTexture> ct = canvas(272.0, 193.0);
        HexGlassRimState card = {
            .width = 272, .height = 193, .radius = 22, .dpp = 2,
            .sanguine_w = 1, .strength = 1, .zoom = 1, .voice = 0.7f, .pulse = 0.3f, .dock_t = 1,
            .reach_from = 18, .reach_to = 92,
        };
        assert([rim renderState:card intoTexture:ct]);
        double topRed = red(glow(ct, CGRectMake(0, 6, 12, 24)));
        double botRed = red(glow(ct, CGRectMake(0, 120, 12, 48)));
        assert(topRed > 10.0 && fabs(botRed) < 1.5);
    }

    // The same light on the same glass is not drawn again, and glass that can't be seen not at all.
    CALayer *host = [CALayer layer];
    __weak HexGlassRim *left = nil;
    @autoreleasepool {
        HexGlassRimState s = base;
        [rim show:s at:CGPointZero];
        uint64_t from = rim.drawn;
        assert(rim.layer.hidden); // it is on nothing yet
        [host addSublayer:rim.layer];
        for (int i = 0; i < 5; i++) [rim show:s at:CGPointZero];
        assert(rim.drawn == from + 1 && !rim.layer.hidden);
        [rim show:s at:CGPointMake(12.0, 0.0)];
        assert(rim.drawn == from + 1 && rim.layer.frame.origin.x == 12.0); // moving it is free
        s.voice = 0.7f;
        [rim show:s at:CGPointZero];
        assert(rim.drawn == from + 2);
        CGSize room = rim.layer.drawableSize;
        s.width += 3.0f;
        [rim show:s at:CGPointZero];
        assert(rim.drawn == from + 3 && CGSizeEqualToSize(rim.layer.drawableSize, room)); // and so is most growing
        const float none[][3] = { { 0, 44, 2 }, { 300, 1, 2 }, { NAN, 44, 2 }, { 300, 44, 0 }, { 9000, 44, 2 } };
        for (int i = 0; i < 5; i++) {
            s.width = none[i][0];
            s.height = none[i][1];
            s.dpp = none[i][2];
            [rim show:s at:CGPointZero];
            assert(rim.layer.hidden && rim.drawn == from + 3);
        }
        left = rim;
        rim = nil;
    }
    assert(host.sublayers.count == 0 && left == nil); // it leaves nothing behind
}
#endif
