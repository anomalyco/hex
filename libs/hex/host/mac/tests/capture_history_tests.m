// Headless ASan+UBSan tests and env-gated (CH_SNAP_DIR) PNG snapshots for Capture History v4.
// No window opens, no focus is taken, no sound plays.
#ifdef NDEBUG
#undef NDEBUG
#endif
#ifndef HEX_PARITY_SNAPSHOT
#define HEX_PARITY_SNAPSHOT 1
#endif
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#import "capture_history_mac.m"

#define EQ(a, b) assert([a isEqualToString:b])
static int g_checks;
#define RUN(fn) do { @autoreleasepool { fn(); } g_checks++; printf("ok  %s\n", #fn); } while (0)

static NSArray<ChItem *> *parse(NSString *j) {
    NSData *d = [j dataUsingEncoding:NSUTF8StringEncoding];
    return ch_parse_items(d.bytes, d.length);
}
static uint64_t abi_items(NSString *j) { NSData *d = [j dataUsingEncoding:NSUTF8StringEncoding]; return hex_mac_capture_history_set_items(d.bytes, d.length); }
static uint64_t abi_state(uint64_t k, uint64_t c, NSString *s) { NSData *d = [s dataUsingEncoding:NSUTF8StringEncoding]; return hex_mac_capture_history_set_state(k, c, d.length ? d.bytes : NULL, d.length); }
static uint64_t poll1(NSString **out) {
    uint64_t a = 99; uint8_t buf[512];
    uint64_t n = hex_mac_capture_history_poll(&a, 1, buf, sizeof buf);
    if (out) *out = [[NSString alloc] initWithBytes:buf length:n encoding:NSUTF8StringEncoding];
    return a;
}
static void expect(uint64_t act, NSString *payload) {
    NSString *p; uint64_t a = poll1(&p);
    if (a != act || ![p isEqualToString:payload]) { printf("event %llu '%s', wanted %llu '%s'\n", a, p.UTF8String, act, payload.UTF8String); assert(0); }
}
static void drain(void) { while (poll1(NULL)) {} }
static ChItem *mk(NSString *ident, int kind, int64_t at) {
    return ch_item_parse(@{ @"id": ident, @"kind": ch_kind_slug(kind), @"name": [ident stringByAppendingString:@".png"], @"at_ms": @(at) });
}
static const int64_t MIN_MS = 60000;
static NSArray<ChItem *> *series(const int *mins, int n) { // minutes before 18:00 on one day
    NSMutableArray *a = [NSMutableArray new];
    for (int i = 0; i < n; i++) [a addObject:mk([NSString stringWithFormat:@"s%d", i], CH_SHOT, ch_mock_at(2026, 12, 30, 18, 0) - mins[i] * MIN_MS)];
    return a;
}
static HexChView *scene(NSString *s) { return (HexChView *)hex_snap_capture_history(s, YES); }
static void click(HexChView *v, CGPoint p) { ch_down(v, p, 1); ch_up(v, p); ch_plan(v); }
static CGRect tile_rect(HexChView *v, int i) { ch_plan(v); return CGRectOffset(ch_tiles(v)[i], 0, -v->scroll[CH_SC_GRID]); }
static BOOL has(HexChView *v, int act, NSInteger arg) { ch_plan(v); return !CGRectIsEmpty(ch_rect_of(v, act, arg)); }
static void act(HexChView *v, int a, NSInteger arg) { ch_plan(v); CGRect r = ch_rect_of(v, a, arg); assert(!CGRectIsEmpty(r)); click(v, ch_ctr(r)); }

static void test_json(void) {
    NSArray<ChItem *> *l = parse(@"[{\"id\":\"a\",\"kind\":\"screenshot\",\"name\":\"A.png\",\"path\":\"/m/A.png\",\"preview\":\"/m/p.png\",\"at_ms\":1000,"
        "\"size_bytes\":2048,\"private\":true,\"pinned\":true,\"ocr\":\"hello\",\"ocr_state\":1},"
        "{\"id\":7,\"kind\":\"recording\",\"path\":\"/m/r.mp4\",\"at_ms\":5000,\"duration_ms\":18000,\"sidecar\":true,\"summary\":\"walk\"},"
        "{\"id\":\"o\",\"kind\":\"ocr\",\"at_ms\":3000,\"conflict\":true,\"ocr\":\"one two\\nthree\",\"ocr_state\":1},"
        "{\"id\":\"n\",\"kind\":\"annotation\",\"at_ms\":2000,\"summary\":null,\"private\":null},"
        "{\"id\":\"a\",\"kind\":\"screenshot\"},{\"id\":\"x\",\"kind\":\"weird\"},{\"kind\":\"screenshot\"},42]");
    assert(l.count == 4);
    EQ(l[0]->ident, @"7"); EQ(l[0]->name, @"r.mp4");
    assert(l[0]->kind == CH_REC && l[0]->durMs == 18000 && l[0]->sidecar);
    assert(l[1]->kind == CH_OCR && l[1]->conflict && l[1]->chars == 13 && l[1]->lines == 2 && l[1]->words == 3);
    assert(l[2]->kind == CH_ANN && !l[2]->priv && l[2]->summary.length == 0);
    assert(l[3]->priv && l[3]->pinned && l[3]->bytes == 2048 && l[3]->ocrState == CH_OCR_DONE);
    EQ(l[3]->preview, @"/m/p.png");
    assert(!parse(@"{}") && !parse(@"[") && !parse(@"nope"));
    assert(parse(@"[]").count == 0 && parse(@"[]"));
    l = parse(@"[{\"id\":\"z\",\"kind\":\"screenshot\",\"at_ms\":-5,\"size_bytes\":1e300,\"ocr_state\":9,\"private\":[1]}]");
    assert(l[0]->atMs == 0 && l[0]->ocrState == 2 && l[0]->bytes > 0);
    ChItem *i = mk(@"q", CH_OCR, ch_mock_at(2026, 12, 30, 14, 38));
    EQ(ch_fmt_clock(i->atMs), @"2:38 PM"); EQ(ch_fmt_clock(ch_mock_at(2026, 12, 30, 0, 5)), @"12:05 AM");
    int64_t now = ch_mock_at(2026, 12, 30, 15, 0);
    EQ(ch_fmt_day(i->atMs, now), @"Today"); EQ(ch_fmt_day(ch_mock_at(2026, 12, 29, 1, 0), now), @"Yesterday");
    EQ(ch_fmt_day(ch_mock_at(2026, 12, 23, 1, 0), now), @"Dec 23"); EQ(ch_fmt_day(ch_mock_at(2025, 11, 14, 9, 0), now), @"Nov 14, 2025");
    EQ(ch_fmt_day(ch_mock_at(2026, 12, 31, 23, 0), ch_mock_at(2027, 1, 1, 1, 0)), @"Yesterday");
    EQ(ch_save_name(i), @"OCR 2026-12-30 14.38.12.txt");
    EQ(ch_save_name(mk(@"q", CH_SHOT, i->atMs)), @"Screenshot 2026-12-30 14.38.12.png");
    EQ(ch_fmt_quota(142ull << 20, 512ull << 20), @"142 / 512 MB"); EQ(ch_fmt_dur(18), @"0:18"); EQ(ch_fmt_size(18 << 20, YES), @"18 MB");
    assert(ch_looks_like_code(@"fn main() {\n  run();\n}") && ch_looks_like_code(@"BUILD=1 ./run --fast"));
    assert(!ch_looks_like_code(@"Keep floating glass plates under eight per frame; reserve blur for thumbnails."));
}

static void test_bursts(void) {
    const int a[] = { 0, 30, 60, 61, 70, 80 }; // 30 apart and 60 span hold; 61 breaks
    NSArray<ChBurst *> *b = ch_bursts(series(a, 6), NSMakeRange(0, 6));
    assert(b.count == 2 && b[0]->range.length == 3 && b[1]->range.location == 3);
    const int c[] = { 0, 5, 10, 41, 45, 50 };
    assert(ch_bursts(series(c, 6), NSMakeRange(0, 6)).count == 2);
    const int d[] = { 0, 5, 10, 100, 110, 300, 305, 310 }; // a short middle group joins the nearer side
    b = ch_bursts(series(d, 8), NSMakeRange(0, 8));
    assert(b.count == 2 && b[0]->range.length == 5 && b[1]->range.length == 3);
    const int e[] = { 0, 100, 200, 300 };
    assert(ch_bursts(series(e, 4), NSMakeRange(0, 4)).count == 1);
    const int f[] = { 0, 60, 65, 170, 300, 305, 310, 400 }; // two short neighbours pair up first
    b = ch_bursts(series(f, 8), NSMakeRange(0, 8));
    assert(b.count == 2 && b[0]->range.length == 4);
    NSArray *two = @[ mk(@"1", CH_SHOT, ch_mock_at(2026, 12, 30, 0, 10)), mk(@"2", CH_SHOT, ch_mock_at(2026, 12, 29, 23, 50)) ];
    NSArray<ChDay *> *days = ch_days(two, ch_mock_at(2026, 12, 30, 9, 0));
    assert(days.count == 2); EQ(days[1]->label, @"Yesterday");
}

static void test_geometry(void) {
    assert(ch_cols(841) == 4 && ch_cols(840) == 3 && ch_cols(666) == 3 && ch_cols(665) == 2 && ch_cols(371) == 2 && ch_cols(370) == 1 && ch_cols(0) == 1);
    assert(!ch_needs_blur(CGSizeMake(1440, 900)) && !ch_needs_blur(CGSizeMake(1920, 1080)));
    assert(ch_needs_blur(CGSizeMake(1000, 1000)) && ch_needs_blur(CGSizeMake(3000, 1000)) && ch_needs_blur(CGSizeMake(600, 1200)));
    ChHover h = ch_hover_geom(CGSizeMake(204, 144));
    assert(h.k == 1 && CGRectEqualToRect(h.lay.copyFace, thumbCardLayout(204, 144).copyFace));
    h = ch_hover_geom(CGSizeMake(170, 119));
    assert(h.k < 1 && h.k > 0.7);
}

static void test_filter(void) {
    HexChView *v = scene(@"default");
    assert(v->list.count == 20 && v->fcount[0] == 20 && v->fcount[2] == 3 && v->fcount[3] == 2 && v->fcount[4] == 3);
    assert(v->scount[1] + v->scount[2] == 20 && v->scount[3] == 1);
    act(v, CH_A_FILTER, 2); assert(v->list.count == 3 && v->list[0]->kind == CH_REC);
    act(v, CH_A_SOURCE, CH_SRC_PINNED); assert(v->list.count == 0 && ch_empty_kind(v) == CH_EMPTY_FILTER);
    act(v, CH_A_SHOW_ALL, 0); assert(v->list.count == 20);
    act(v, CH_A_SOURCE, CH_SRC_SAVED); for (ChItem *i in v->list) assert(!i->priv);
    act(v, CH_A_SOURCE, CH_SRC_ALL);
    ch_set_query(v, @"BATTERY");
    assert(v->list.count == 1); EQ(v->list[0]->ident, @"m3"); EQ(v->list[0]->snippet, @"Battery 84% · 14°C");
    ch_set_query(v, @"walkthrough"); assert(v->list.count == 1 && !v->list[0]->snippet.length);
    ChConfig c = v->cfg; c.flags = (c.flags & ~CH_CFG_OCR_MODE_MASK) | (1ull << CH_CFG_OCR_MODE_SHIFT);
    ch_set_config(v, c);
    EQ(ch_placeholder(v), @"Search captures…");
    ch_set_query(v, @"battery"); assert(!v->list.count && ch_empty_kind(v) == CH_EMPTY_SEARCH);
    ch_set_query(v, @"toolchain"); assert(v->list.count == 1 && v->list[0]->kind == CH_OCR); // text captures always match
    act(v, CH_A_CLEAR, 0); assert(v->list.count == 20);
    act(v, CH_A_FILTER, 4); assert(v->list.count == 3);
    c.flags &= ~CH_CFG_SAVE_OCR_CAPTURES; ch_set_config(v, c);
    assert(v->filter == 0 && v->list.count == 17 && !has(v, CH_A_FILTER, 4));
    ch_set_items(v, @[]); assert(ch_empty_kind(v) == CH_EMPTY_NEW);
    act(v, CH_A_CAPTURE, 0); expect(CH_EVT_TRIGGER_CAPTURE, @"");
    c.flags &= ~CH_CFG_HISTORY_ENABLED; ch_set_config(v, c);
    assert(ch_empty_kind(v) == CH_EMPTY_OFF && has(v, CH_A_SETTINGS, 0));
    act(v, CH_A_ENABLE, 0); expect(CH_EVT_SET_SETTING, @"history_enabled=true");
}

static NSBitmapImageRep *render(NSView *v, CGFloat k) {
    NSSize sz = v.bounds.size;
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:lround(sz.width * k) pixelsHigh:lround(sz.height * k)
        bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSCalibratedRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
    rep = [rep bitmapImageRepByRetaggingWithColorSpace:NSColorSpace.sRGBColorSpace];
    rep.size = sz;
    [v cacheDisplayInRect:v.bounds toBitmapImageRep:rep];
    return rep;
}
// Brightness just outside the left edge of a tile, where the selection ring sits.
static double ring_px(HexChView *v) {
    ch_dirty(v);
    CGRect r = tile_rect(v, 0);
    NSBitmapImageRep *rep = render(v, 1);
    unsigned char *p = rep.bitmapData + (long)CGRectGetMidY(r) * rep.bytesPerRow + ((long)r.origin.x - 1) * 4;
    return p[0] / 255.0;
}

static void test_selection(void) {
    HexChView *v = scene(@"default");
    assert(v->L.rail && !v->L.insp && v->selIdx == 0);
    for (int i = 0; i < 20; i++) assert(!ch_ring(v, i));
    assert(ring_px(v) < 0.3);
    v->hoverId = nil;
    // no invisible target for destructive keys
    ch_key(v, 51, @""); expect(CH_EVT_NONE, @"");
    CGRect r = tile_rect(v, 1);
    CGPoint edge = CGPointMake(r.origin.x + 20, r.origin.y + 20); // the empty top-left corner
    click(v, edge);
    assert(v->expanded); EQ(v->selId, @"m1");
    assert(v->L.rail && v->details);
    ch_key(v, 124, @""); ch_plan(v); EQ(v->selId, @"m2");
    assert(ch_key(v, 53, @"") && !v->expanded);

    assert(ch_key(v, 34, @"i")); ch_plan(v);
    assert(v->L.insp && ch_ring(v, 2) && !ch_ring(v, 0));
    click(v, edge);
    r = tile_rect(v, 0); edge = CGPointMake(r.origin.x + 20, r.origin.y + 20);
    click(v, edge);
    assert(!v->expanded && v->selIdx == 0 && ch_ring(v, 0));
    v->hoverId = nil;
    assert(ring_px(v) > 0.8);
    ch_key(v, 125, @""); assert(v->selIdx == 2);
    ch_key(v, 126, @""); assert(v->selIdx == 0);
    click(v, edge); ch_down(v, edge, 2); ch_up(v, edge);
    assert(v->expanded);
    ch_back(v); act(v, CH_A_EXPAND, -1); assert(v->expanded);
    // removal hands over to the neighbour; undo brings it back
    NSArray *all = v->items;
    ch_do(v, CH_A_DELETE, -1); expect(CH_EVT_DELETE, @"m0");
    ch_apply_state(v, CH_STATE_UNDO, 9000, @"Screenshot");
    ch_set_items(v, [all subarrayWithRange:NSMakeRange(1, 19)]);
    EQ(v->selId, @"m1");
    act(v, CH_A_UNDO, 0); expect(CH_EVT_UNDO, @"");
    ch_set_items(v, all); EQ(v->selId, @"m0");
    v->cfg.flags |= CH_CFG_CONFIRM_DELETE;
    ch_do(v, CH_A_DELETE, -1); expect(CH_EVT_NONE, @"");
    assert(v->sheet == CH_SHEET_CONFIRM);
    act(v, CH_A_CONFIRM, 0); expect(CH_EVT_DELETE, @"m0");
    assert(!v->sheet);
}

static void check_bounds(HexChView *v) {
    ch_dirty(v); ch_plan(v);
    CGRect win = CGRectInset(v.bounds, -0.5, -0.5);
    for (int i = 0; i < CH_P_COUNT; i++) {
        CGRect a = v->L.plates[i];
        if (CGRectIsEmpty(a)) continue;
        assert(CGRectContainsRect(win, a));
        if (i >= CH_P_DETAILS) continue;
        if (!CGRectIsEmpty(v->L.copy)) assert(!CGRectIntersectsRect(a, v->L.copy));
        for (int k = i + 1; k < CH_P_DETAILS; k++)
            if (CGRectIntersectsRect(a, v->L.plates[k])) { printf("plates %d/%d overlap at %gx%g\n", i, k, win.size.width, win.size.height); assert(0); }
        if (v->L.insp && !v->L.inspOverlay) assert(!CGRectIntersectsRect(a, v->L.plates[CH_P_INSP]));
    }
    for (int i = 0; i < v->nhits; i++) assert(CGRectContainsRect(win, v->hits[i].r));
    if (v->expanded) assert(CGRectContainsRect(v.bounds, v->L.media) && CGRectContainsRect(v.bounds, v->L.copy));
    else for (NSUInteger i = 0; i < v->list.count; i++) {
        CGRect t = ch_tiles(v)[i];
        assert(t.origin.x >= v->L.pane.origin.x && CGRectGetMaxX(t) <= CGRectGetMaxX(v->L.pane) && t.size.height >= 119 && t.origin.y >= v->L.top);
    }
}
static void test_layout(void) {
    HexChView *v = scene(@"default");
    assert(CGRectEqualToRect(v->L.plates[CH_P_RAIL], CGRectMake(10, 10, 212, 740)) && v->L.cols == 4 && v->L.top == 58);
    v->inspOn = YES; ch_dirty(v); ch_plan(v);
    assert(CGRectEqualToRect(v->L.plates[CH_P_INSP], CGRectMake(822, 10, 308, 740)) && v->L.top == 0 && ch_tiles(v)[0].origin.y > 40);
    CGFloat ws[] = { 608, 679, 680, 719, 720, 779, 900, 919, 920, 1000, 1140, 1240, 1320, 1700 };
    for (unsigned w = 0; w < sizeof ws / sizeof ws[0]; w++) for (int mode = 0; mode < 8; mode++) {
        [v setFrameSize:NSMakeSize(ws[w], w % 2 ? 424 : 760)];
        v->railOn = mode & 1; v->inspOn = (mode & 2) != 0; v->searchFocus = mode >= 4; v->expanded = NO;
        ch_apply_state(v, CH_STATE_UNDO, 5000, @"A rather long capture name that goes on and on.png");
        check_bounds(v);
        assert(v->L.rail == (v->railOn && ws[w] >= 720));
        assert(v->L.insp == (v->inspOn && ws[w] >= 680) && v->L.inspOverlay == (v->L.insp && ws[w] < 920));
        if (mode >= 4) { v->sheet = mode - 3; v->sheetId = @"m0"; check_bounds(v); v->sheet = 0; continue; }
        if (mode & 2) continue;
        for (int i = 0; i <= 8; i++) {
            ch_expand(v, i); v->details = i % 2 || i == 2;
            check_bounds(v);
            assert(v->L.rail == (v->railOn && ws[w] >= 920));
            if (i == 4) assert(!CGRectIsEmpty(v->L.plates[CH_P_BMID]));
        }
    }
    [v setFrameSize:NSMakeSize(900, 700)]; v->expanded = NO; v->railOn = v->inspOn = NO; v->searchFocus = NO; ch_dirty(v); ch_plan(v);
    assert(!v->L.compact && v->L.searchCircle && !v->L.wrap);
    [v setFrameSize:NSMakeSize(700, 700)]; v->searchFocus = YES; ch_plan(v);
    assert(v->L.compact && v->L.wrap);
    // footer strings never truncate
    uint64_t cap = 512ull << 20;
    assert(ch_tw(ch_fmt_quota(cap, cap), 10.5, CH_REG) <= 184 - 34 && ch_tw(ch_fmt_quota(cap * 40, cap * 40), 10.5, CH_REG) <= 150);
    for (uint64_t f = 0; f < 4; f++) assert(ch_tw(ch_ocr_status((ChConfig){ (MIN(f, 2ull) << 6) | (f == 3 ? 256 : 0), 7, 0, 0 }), 10.5, CH_REG) <= 124);
}

static void test_actions(void) {
    HexChView *v = scene(@"default");
    CGRect r = tile_rect(v, 0);
    ch_move(v, ch_ctr(r)); ch_plan(v);
    EQ(v->hoverId, @"m0");
    ChHover h = ch_hover_geom(r.size);
    assert(ch_hit_at(v, ch_ctr(ch_hover_rect(h, r, h.lay.dismissHit))).act == CH_A_TILE);
    act(v, CH_A_COPY, 0); expect(CH_EVT_COPY, @"m0");
    act(v, CH_A_EDIT, 0); expect(CH_EVT_OPEN_EDIT, @"m0");
    act(v, CH_A_PIN, 0); expect(CH_EVT_PIN, @"m0");
    act(v, CH_A_DELETE, 0); expect(CH_EVT_DELETE, @"m0");
    r = tile_rect(v, 4); ch_move(v, ch_ctr(r));
    act(v, CH_A_REVEAL, 4); expect(CH_EVT_REVEAL, @"m4");
    act(v, CH_A_PLAY, 4); assert(v->expanded && v->player->playing);
    ch_key(v, 49, @" "); assert(!v->player->playing);
    CGRect s = ch_rect_of(v, CH_A_SEEK, 0);
    click(v, ch_ctr(s)); assert(fabs(v->player->pos - 9) < 0.5);
    act(v, CH_A_MUTE, 0); assert(v->player->muted);
    ch_key(v, 53, @""); assert(!v->player->ident && !v->expanded);
    ch_apply_state(v, CH_STATE_UNDO, 3000, @"x"); act(v, CH_A_DISMISS, 0); expect(CH_EVT_DISMISS_UNDO, @"");
    assert(ch_chord(v, @"r", NSEventModifierFlagCommand, NO)); expect(CH_EVT_REFRESH, @"");

    // inspector actions and OCR states
    ch_key(v, 34, @"i"); ch_select(v, 0); ch_dirty(v);
    act(v, CH_A_COPY_OCR, -1); expect(CH_EVT_COPY_OCR, @"m0");
    assert(ch_chord(v, @"s", NSEventModifierFlagCommand | NSEventModifierFlagShift, NO)); expect(CH_EVT_SAVE_AS, @"m0");
    assert(ch_chord(v, @"c", NSEventModifierFlagCommand, NO)); expect(CH_EVT_COPY, @"m0");
    assert(!ch_chord(v, @"c", NSEventModifierFlagCommand, YES));
    ChItem *it = ch_sel(v); it->ocr = @""; it->ocrState = 0; ch_item_refresh(it);
    v->cfg.flags = (v->cfg.flags & ~CH_CFG_OCR_MODE_MASK) | (1ull << 6); ch_dirty(v);
    act(v, CH_A_EXTRACT, -1); expect(CH_EVT_EXTRACT_OCR, @"m0"); assert(it->ocrState == CH_OCR_PENDING);
    ch_apply_state(v, CH_STATE_OCR_RESULT, 0, @"m0"); assert(it->ocrState == CH_OCR_IDLE && it->ocrFailed);
    ch_apply_state(v, CH_STATE_OCR_RESULT, 1, @"m0\nfound\nthis"); assert(it->ocrState == CH_OCR_DONE && it->lines == 2);

    // send
    v->snap = NO; // exercises the live event path without a window
    ch_do(v, CH_A_SEND, -1); expect(CH_EVT_REQUEST_SESSIONS, @"");
    ch_apply_state(v, CH_STATE_SESSIONS, CH_SEND_READY, @"s1\tAlpha\t/src/hex\t1\r\ns2\tBeta\tother\tfalse\n\n");
    assert(v->sessions.count == 2 && v->sessions[0]->busy && !v->sessions[1]->busy);
    v->sendQuery = @"bet"; v->stale = YES;
    act(v, CH_A_SEND_ROW, 0); expect(CH_EVT_SEND_SESSION, @"s2\tm0\t");
    assert(v->sendState == CH_SEND_SENDING);
    ch_apply_state(v, CH_STATE_SEND, CH_SEND_SENT, @"Sent to Beta"); assert(!v->sheet && v->toastKind == 1);
    v->snap = YES;

    // settings
    act(v, CH_A_SETTINGS, 0); assert(v->sheet == CH_SHEET_SETTINGS && v->L.plates[CH_P_SHEET].size.width == 412);
    act(v, CH_A_TOGGLE, 7); expect(CH_EVT_SET_SETTING, @"confirm_delete=true");
    act(v, CH_A_TOGGLE, 0); expect(CH_EVT_SET_SETTING, @"default_rail=false"); assert(!v->railOn);
    act(v, CH_A_TOGGLE, 0); expect(CH_EVT_SET_SETTING, @"default_rail=true");
    act(v, CH_A_TOGGLE, 2); expect(CH_EVT_SET_SETTING, @"remember_panes=false");
    act(v, CH_A_TOGGLE, 3); expect(CH_EVT_SET_SETTING, @"save_ocr_captures=false");
    act(v, CH_A_TOGGLE, 3); drain();
    act(v, CH_A_OCRMODE, 2); expect(CH_EVT_SET_SETTING, @"ocr_mode=indexed");
    act(v, CH_A_DAYS, 3); expect(CH_EVT_SET_SETTING, @"history_days=30");
    act(v, CH_A_COMP, 0); expect(CH_EVT_OPEN_COMP_SETTINGS, @"");
    ch_key(v, 44, @"?"); assert(v->sheet == CH_SHEET_KEYS); ch_key(v, 53, @""); assert(!v->sheet);

    // menus
    for (int i = 0; i < 5; i++) {
        NSMenu *m = ch_menu(v, v->list[i], @selector(chMenu:));
        assert(m.numberOfItems >= 5 && ([m indexOfItemWithTitle:@"Copy Text (OCR)"] >= 0) == (v->list[i]->kind == CH_SHOT));
        NSMenuItem *cp = [m itemWithTag:CH_A_COPY];
        [v chMenu:cp]; expect(CH_EVT_COPY, v->list[i]->ident);
    }
    // jump to day and wheel
    act(v, CH_A_JUMP, 1); assert(v->scroll[CH_SC_GRID] > 100);
    CGFloat was = v->scroll[CH_SC_GRID];
    assert(ch_wheel(v, ch_ctr(v->L.pane), -40) && v->scroll[CH_SC_GRID] < was);
    // expiry
    ch_apply_state(v, CH_STATE_COPIED, 1, @"m0"); ch_apply_state(v, CH_STATE_TOAST, 2, @"Nope");
    assert(ch_copied(v, v->list[0]) && ch_tick(v));
    v->fixedNow += 1.7; assert(ch_tick(v) && !ch_copied(v, v->list[0]) && v->toastEnd > 0);
    v->fixedNow += 1; ch_tick(v); assert(v->toastEnd == 0);
}

static void test_abi(void) {
    drain();
    assert(!hex_mac_capture_history_is_open());
    assert(!hex_mac_capture_history_set_items(NULL, 0) && !hex_mac_capture_history_set_items(NULL, 10));
    assert(!hex_mac_capture_history_set_items((const uint8_t *)"[]", 1ull << 40) && !abi_items(@"{\"a\":1}"));
    assert(!hex_mac_capture_history_set_config(3ull << 6, 7, 0, 0) && !hex_mac_capture_history_set_config(3ull << 9, 7, 0, 0));
    assert(!abi_state(0, 0, @"") && !abi_state(8, 0, @"") && !abi_state(1, 3, @"x") && !abi_state(3, 8, @"") && !abi_state(5, 0, @"a") && !abi_state(6, 1, @""));
    assert(!hex_mac_capture_history_set_state(1, 0, NULL, 5));
    const uint8_t bad[] = { 0xFF, 0xFE };
    assert(!hex_mac_capture_history_set_state(1, 0, bad, 2));
    assert(!hex_mac_capture_history_poll(NULL, 0, NULL, 0));
    expect(CH_EVT_NONE, @"");

    assert(abi_items(@"[{\"id\":\"a\",\"kind\":\"screenshot\",\"at_ms\":1000}]"));
    assert(abi_state(CH_STATE_EXPORT_DIR, 0, @"/exports")); EQ(g_ch_export_dir, @"/exports");
    assert(hex_mac_capture_history_open() == 1 && hex_mac_capture_history_is_open() == 1);
    uint64_t gen = ch_gen_now();
    assert(hex_mac_capture_history_open() == 1 && ch_gen_now() == gen);
    HexChView *v = ch_live(gen);
    assert(v && !v.window && v->list.count == 1);
    assert(hex_mac_capture_history_set_config(CH_CFG_HISTORY_ENABLED | CH_CFG_DEFAULT_INSPECTOR | (1ull << 9), 30, 10, 100));
    assert(v->inspOn && !v->railOn && v->cfg.days == 30 && ch_is_dark(v));
    assert(abi_state(CH_STATE_TOAST, 1, @"Hello")); EQ(v->toast, @"Hello");
    assert(abi_state(CH_STATE_UNDO, 9000, @"a.png") && fabs(v->undoEnd - ch_now(v) - 9) < 0.5);
    assert(abi_state(CH_STATE_UNDO, 0, @"") && v->undoEnd == 0);
    assert(abi_state(CH_STATE_SESSIONS, CH_SEND_READY, @"s\tT\tf\t0") && v->sessions.count == 1);
    assert(abi_state(CH_STATE_SEND, CH_SEND_FAILED, @"Down") && v->sendState == CH_SEND_FAILED);
    assert(abi_state(CH_STATE_COPIED, 2, @"a")); EQ(v->ocrCopiedId, @"a");
    assert(abi_state(CH_STATE_OCR_RESULT, 1, @"a\nwords")); EQ(v->list[0]->ocr, @"words");
    hex_mac_capture_history_close();
    assert(!hex_mac_capture_history_is_open() && !ch_live(gen) && v->media->thumbs.count == 0);
    expect(CH_EVT_CLOSED, @"");
    hex_mac_capture_history_close(); expect(CH_EVT_NONE, @"");

    // remembered panes outlive a close; without remember, defaults apply
    hex_mac_capture_history_open();
    hex_mac_capture_history_set_config(CH_CFG_HISTORY_ENABLED | CH_CFG_DEFAULT_RAIL | CH_CFG_REMEMBER_PANES, 7, 0, 0);
    v = ch_live(ch_gen_now()); assert(v->railOn && ch_gen_now() > gen);
    ch_do(v, CH_A_RAIL, 0); ch_key(v, 53, @"");
    expect(CH_EVT_CLOSED, @""); assert(!hex_mac_capture_history_is_open());
    hex_mac_capture_history_open();
    hex_mac_capture_history_set_config(CH_CFG_HISTORY_ENABLED | CH_CFG_DEFAULT_RAIL | CH_CFG_REMEMBER_PANES, 7, 0, 0);
    assert(!ch_live(ch_gen_now())->railOn);
    hex_mac_capture_history_set_config(CH_CFG_HISTORY_ENABLED | CH_CFG_DEFAULT_RAIL, 7, 0, 0);
    hex_mac_capture_history_close(); hex_mac_capture_history_open();
    assert(ch_live(ch_gen_now())->railOn);
    hex_mac_capture_history_close(); drain();

    // queue cap, UTF-8 safe truncation, other threads
    dispatch_apply(100, dispatch_get_global_queue(0, 0), ^(size_t i) { ch_emit(CH_EVT_COPY, [NSString stringWithFormat:@"%zu", i]); });
    int n = 0; while (poll1(NULL)) n++;
    assert(n == 64);
    ch_emit(CH_EVT_COPY, @"ab€");
    uint64_t a = 0; uint8_t buf[8];
    assert(hex_mac_capture_history_poll(&a, 0, buf, 8) == 0);
    assert(hex_mac_capture_history_poll(&a, 1, buf, 4) == 2 && a == CH_EVT_COPY);
    ch_emit(CH_EVT_COPY, @"abc");
    assert(hex_mac_capture_history_poll(&a, 1, NULL, 0) == 0 && a == CH_EVT_COPY);
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_global_queue(0, 0), ^{ hex_mac_capture_history_open(); dispatch_semaphore_signal(sem); });
    dispatch_semaphore_wait(sem, DISPATCH_TIME_FOREVER);
    assert(hex_mac_capture_history_is_open());
    gen = ch_gen_now();
    for (int i = 0; i < 100 && !ch_live(gen); i++) CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, true);
    assert(ch_live(gen));
    hex_mac_capture_history_close(); drain();
}

// Real file loading, cancellation, export, and an AVPlayer on a bogus file. Live subviews stay windowless.
static void test_media(void) {
    NSString *dir = [NSTemporaryDirectory() stringByAppendingPathComponent:[@"ch-test-" stringByAppendingString:NSUUID.UUID.UUIDString]];
    [NSFileManager.defaultManager createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:nil];
    NSString *png = [dir stringByAppendingPathComponent:@"shot.png"], *mp4 = [dir stringByAppendingPathComponent:@"clip.mp4"];
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:ch_cg(ch_mock_image(2, 600, 1200))];
    assert([[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:png atomically:YES]);
    assert([@"not a movie" writeToFile:mp4 atomically:YES encoding:NSUTF8StringEncoding error:nil]);
    HexChView *v = ch_open_view(CGRectMake(0, 0, 1140, 760), 1);
    [v installLiveViews];
    v->cfg.flags |= CH_CFG_HISTORY_ENABLED | CH_CFG_SAVE_OCR_CAPTURES; v->railOn = v->inspOn = YES;
    NSArray *items = @[ ch_item_parse(@{ @"id": @"s", @"kind": @"screenshot", @"path": png, @"at_ms": @3000 }),
                        ch_item_parse(@{ @"id": @"r", @"kind": @"recording", @"path": mp4, @"at_ms": @2000 }),
                        ch_item_parse(@{ @"id": @"o", @"kind": @"ocr", @"ocr": @"selectable text", @"at_ms": @1000 }) ];
    ch_set_items(v, items);
    ch_sync(v);
    assert(v->glass && !v->field.hidden);
    assert(!ch_media_get(v->media, items[1], YES) && !ch_media_get(v->media, items[0], NO));
    for (int i = 0; i < 500 && (!v->media->thumbs[png] || v->media->pending.count); i++) CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, true);
    ChThumb *t = ch_media_get(v->media, items[0], YES);
    assert(t && t->cover && ((ChItem *)items[0])->px.height == 1200 && ch_thumb_soft(t));
    ch_select(v, 1); ch_dirty(v); ch_sync(v);
    assert(v->player->av && v->player->clip.superview == v);
    ch_expand(v, 1); ch_sync(v);
    ch_select(v, 2); ch_dirty(v); ch_sync(v);
    assert(!v->player->av && !v->liveClip.hidden);
    EQ([(NSTextView *)v->textScroll.documentView string], @"selectable text");
    ch_open_sheet(v, CH_SHEET_SEND, @"o"); ch_sync(v); drain();
    assert(!v->sendField.hidden);
    ch_open_sheet(v, CH_SHEET_SETTINGS, nil); ch_sync(v); assert(!v->scrim.hidden);

    NSURL *out = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:@"out.png"]];
    assert(ch_export(items[0], out) && ch_export(items[0], out) && ch_export(items[2], out));
    EQ([NSString stringWithContentsOfURL:out encoding:NSUTF8StringEncoding error:nil], @"selectable text");
    assert(ch_export(items[0], [NSURL fileURLWithPath:png]));
    ch_select(v, 1);
    ch_media_clear(v->media);
    assert(!ch_media_get(v->media, items[0], NO));
    ch_teardown(v);
    CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.2, false);
    assert(!v->player->av && !v->media->thumbs.count && !v->media->pending.count);
    [NSFileManager.defaultManager removeItemAtPath:dir error:nil];
}

static void test_snapshots(void) {
    const char *env = getenv("CH_SNAP_DIR"), *extra = getenv("CH_SNAP_EXTRA");
    NSString *dir = env && *env ? @(env) : nil;
    if (dir) assert([NSFileManager.defaultManager createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:nil]);
    NSArray *all = @[ @"default", @"hover", @"inspector", @"ocr_inspector", @"collapsed", @"expanded", @"settings", @"history_off", @"narrow_608" ];
    if (extra) all = [all arrayByAddingObjectsFromArray:[@(extra) componentsSeparatedByString:@","]];
    for (NSString *s in all) for (int d = 0; d < 2; d++) @autoreleasepool {
        HexChView *v = (HexChView *)hex_snap_capture_history(s, !d);
        assert(v && !v.window);
        check_bounds(v);
        NSBitmapImageRep *rep = render(v, dir ? 2 : 0.5);
        assert(rep.CGImage);
        if (!dir) continue;
        NSString *out = [dir stringByAppendingPathComponent:[NSString stringWithFormat:@"%@-%@.png", s, d ? @"light" : @"dark"]];
        BOOL ok = [[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:out atomically:YES];
        assert(ok);
    }
}

int main(void) {
    @autoreleasepool {
        setenv("TZ", "UTC", 1); tzset();
        [NSApplication.sharedApplication setActivationPolicy:NSApplicationActivationPolicyProhibited];
        setvbuf(stdout, NULL, _IOLBF, 0);
        RUN(test_json); RUN(test_bursts); RUN(test_geometry); RUN(test_filter); RUN(test_selection);
        RUN(test_layout); RUN(test_actions); RUN(test_abi); RUN(test_media); RUN(test_snapshots);
        printf("capture_history_tests: %d groups passed\n", g_checks);
    }
    return 0;
}
