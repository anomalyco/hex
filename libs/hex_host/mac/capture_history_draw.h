// Capture History v4: drawing primitives, window layout, the gallery grid, the rail, and the top bar.
// Every painter runs twice: with a nil `ctx` it plans plates and records hits, with one it draws.
#ifndef HEX_CAPTURE_HISTORY_DRAW_H
#define HEX_CAPTURE_HISTORY_DRAW_H
#import "capture_history_media.h"

// ---- Type ----
enum { CH_REG = 0, CH_MED, CH_SEMI, CH_MONO };
static int ch_last_font;
static inline NSFont *ch_font(CGFloat sz, int w) {
    static NSFont *fonts[100][4];
    int i = (int)fmin(99, lround(sz * 2));
    ch_last_font = i * 4 + w;
    if (!fonts[i][w]) fonts[i][w] = w == CH_MONO ? [NSFont monospacedSystemFontOfSize:i / 2.0 weight:NSFontWeightRegular]
        : [NSFont monospacedDigitSystemFontOfSize:i / 2.0 weight:w == CH_SEMI ? NSFontWeightSemibold : w == CH_MED ? NSFontWeightMedium : NSFontWeightRegular];
    return fonts[i][w];
}
static inline id ch_line(NSString *s, NSFont *f) {
    static NSMutableDictionary *cache;
    if (!cache) cache = [NSMutableDictionary new];
    NSString *key = [NSString stringWithFormat:@"%d|%@", ch_last_font, s];
    id l = cache[key];
    if (l) return l;
    NSAttributedString *a = [[NSAttributedString alloc] initWithString:s attributes:@{ NSFontAttributeName: f, (id)kCTForegroundColorFromContextAttributeName: @YES }];
    l = CFBridgingRelease(CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)a));
    if (cache.count > 1500) [cache removeAllObjects];
    if (l) cache[key] = l;
    return l;
}
static inline NSString *ch_oneline(NSString *s) {
    if (s.length > 400) s = [s substringWithRange:[s rangeOfComposedCharacterSequencesForRange:NSMakeRange(0, 400)]];
    return [s rangeOfCharacterFromSet:NSCharacterSet.newlineCharacterSet].location == NSNotFound ? s
        : [[s componentsSeparatedByCharactersInSet:NSCharacterSet.newlineCharacterSet] componentsJoinedByString:@" "];
}
static inline CGFloat ch_tw(NSString *s, CGFloat sz, int w) { return s.length ? ceil(hg_line_w(ch_line(ch_oneline(s), ch_font(sz, w)))) : 0; }
static inline void ch_t(CGContextRef c, NSString *s, CGFloat sz, int w, CGFloat x, CGFloat mid, CGFloat maxW, int align, NSColor *col) {
    if (!c || !s.length || maxW < 4) return;
    NSFont *f = ch_font(sz, w);
    id l = ch_line(ch_oneline(s), f);
    CGFloat tw = hg_line_w(l);
    if (tw > maxW + 0.5) {
        id cut = CFBridgingRelease(CTLineCreateTruncatedLine((__bridge CTLineRef)l, maxW, kCTLineTruncationEnd, (__bridge CTLineRef)ch_line(@"…", f)));
        if (!cut) return;
        l = cut; tw = hg_line_w(l);
    }
    if (align >= 0) x += hg_snap((maxW - tw) * (align ? 1 : 0.5), hg_dpp(c));
    CGContextSetFillColorWithColor(c, col.CGColor);
    CGContextSetTextMatrix(c, CGAffineTransformMakeScale(1, -1));
    CGContextSetTextPosition(c, x, hg_snap(mid + f.capHeight * 0.5, hg_dpp(c)));
    CTLineDraw((__bridge CTLineRef)l, c);
}

// Wrapped text with search terms marked. Returns its height; draws only with a context.
static inline NSAttributedString *ch_attr(NSString *s, CGFloat sz, int w, CGFloat lead, NSColor *col, NSArray *terms, BOOL center) {
    NSMutableParagraphStyle *ps = [NSMutableParagraphStyle new];
    ps.minimumLineHeight = ps.maximumLineHeight = round(sz * lead);
    ps.alignment = center ? NSTextAlignmentCenter : NSTextAlignmentLeft;
    NSMutableAttributedString *a = [[NSMutableAttributedString alloc] initWithString:s ?: @"" attributes:@{
        NSFontAttributeName: ch_font(sz, w), NSForegroundColorAttributeName: col ?: NSColor.blackColor, NSParagraphStyleAttributeName: ps }];
    for (NSString *t in terms) {
        NSRange r = NSMakeRange(0, a.length);
        for (int n = 0; n < 200 && r.length; n++) {
            NSRange m = [a.string rangeOfString:t options:NSCaseInsensitiveSearch range:r];
            if (m.location == NSNotFound) break;
            [a addAttribute:NSBackgroundColorAttributeName value:hg_rgba(HG_AMBER, 0.36) range:m];
            r = NSMakeRange(NSMaxRange(m), a.length - NSMaxRange(m));
        }
    }
    return a;
}
static inline CGFloat ch_para_h(NSAttributedString *a, CGFloat w) {
    static NSCache *cache;
    if (!cache) { cache = [NSCache new]; cache.countLimit = 400; }
    if (!a.length || w < 4) return 0;
    NSDictionary *at = [a attributesAtIndex:0 effectiveRange:NULL];
    NSParagraphStyle *ps = at[NSParagraphStyleAttributeName];
    NSString *body = a.length > 4000 ? [NSString stringWithFormat:@"%lu/%lu", (unsigned long)a.length, (unsigned long)a.string.hash] : a.string;
    NSString *key = [NSString stringWithFormat:@"%.1f|%p|%.0f|%@", w, at[NSFontAttributeName], ps.minimumLineHeight, body];
    NSNumber *h = [cache objectForKey:key];
    if (!h) {
        h = @(ceil([a boundingRectWithSize:NSMakeSize(w, 1e6) options:NSStringDrawingUsesLineFragmentOrigin].size.height));
        [cache setObject:h forKey:key];
    }
    return h.doubleValue;
}
static inline CGFloat ch_para(CGContextRef c, NSAttributedString *a, CGFloat x, CGFloat y, CGFloat w, CGFloat maxH) {
    CGFloat h = ch_para_h(a, w);
    if (c && h > 0) [a drawWithRect:NSMakeRect(x, y, w, fmin(h, maxH)) options:NSStringDrawingUsesLineFragmentOrigin];
    return fmin(h, maxH);
}
// One line with marked search terms.
static inline void ch_marked(NSString *s, CGFloat x, CGFloat mid, CGFloat w, NSColor *col, NSArray *terms) {
    NSMutableAttributedString *a = [ch_attr(ch_oneline(s), 10.5, CH_MONO, 1.3, col, terms, NO) mutableCopy];
    NSMutableParagraphStyle *ps = [NSMutableParagraphStyle new];
    ps.lineBreakMode = NSLineBreakByTruncatingTail;
    [a addAttribute:NSParagraphStyleAttributeName value:ps range:NSMakeRange(0, a.length)];
    [a drawWithRect:NSMakeRect(x, mid - 7, w, 14) options:NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingTruncatesLastVisibleLine];
}

// ---- Colour, icons, shapes ----
static inline NSColor *ch_bg(BOOL d, CGFloat a) { return hg_rgba(d ? 0x1C1C1E : 0xF3F3F6, a); }
static inline NSColor *ch_ink(HexChView *v, CGFloat a) { return hg_ink(v->dark, a); }
#define CH_MUTED 0.52
static inline NSColor *ch_check_ink(BOOL d) { return hg_rgba(d ? 0x1B8F45 : HG_GREEN, 1); }
static inline void ch_icon(CGContextRef c, NSString *n, CGFloat pt, CGFloat x, CGFloat y, NSColor *col) {
    if (!c || !n.length) return;
    if (![n hasPrefix:@"@"]) {
        hg_draw_symbol(c, n, pt, [n isEqualToString:@"checkmark"] ? NSFontWeightSemibold : NSFontWeightMedium, x, y, col);
        return;
    }
    CGFloat s = round(pt * 1.2) / 24; // the 24x24 OpenCode mark, as se_draw_opencode_icon
    CGContextSaveGState(c);
    CGContextTranslateCTM(c, x - 12 * s, y - 12 * s); CGContextScaleCTM(c, s, s);
    CGContextSetFillColorWithColor(c, [col colorWithAlphaComponent:col.alphaComponent * 0.4].CGColor);
    CGContextFillRect(c, CGRectMake(8.4, 10.2, 7.2, 7.2));
    CGContextBeginPath(c);
    CGContextAddRect(c, CGRectMake(4.8, 3, 14.4, 18)); CGContextAddRect(c, CGRectMake(8.4, 6.6, 7.2, 10.8));
    CGContextSetFillColorWithColor(c, col.CGColor); CGContextEOFillPath(c);
    CGContextRestoreGState(c);
}
static inline void ch_fill(CGContextRef c, CGRect r, CGFloat rad, NSColor *col) { if (c) hg_fill(c, r, rad, col); }
static inline void ch_stroke(CGContextRef c, CGRect r, CGFloat rad, CGFloat lw, NSColor *col) { if (c) hg_stroke(c, r, rad, lw, col); }
static inline void ch_hair(CGContextRef c, HexChView *v, CGFloat x, CGFloat y, CGFloat w) { ch_fill(c, ch_R(x, y, w, 0.5), 0, ch_ink(v, HG_HAIR)); }
static inline void ch_well(CGContextRef c, HexChView *v, CGRect r, CGFloat rad) { if (c) hg_draw_control(c, r, rad, HG_SOFT, (HgTouch){ 0 }, v->dark); }
static inline void ch_img(CGContextRef c, id img, CGRect r) {
    if (!c || !img || CGRectIsEmpty(r)) return;
    CGContextSaveGState(c);
    CGContextSetInterpolationQuality(c, kCGInterpolationHigh);
    CGContextTranslateCTM(c, r.origin.x, CGRectGetMaxY(r)); CGContextScaleCTM(c, 1, -1);
    CGContextDrawImage(c, CGRectMake(0, 0, r.size.width, r.size.height), ch_cg(img));
    CGContextRestoreGState(c);
}
static inline void ch_shadow(CGContextRef c, CGRect r, CGFloat rad, CGFloat blur, CGFloat a, NSColor *fill) {
    if (!c) return;
    CGContextSaveGState(c);
    CGContextSetShadowWithColor(c, CGSizeZero, blur, hg_black(a).CGColor);
    hg_fill(c, r, rad, fill);
    CGContextRestoreGState(c);
}
static inline void ch_card_bg(CGContextRef c, CGRect r, BOOL dark) {
    if (!c) return;
    CGGradientRef g = hg_gradient(dark ? @[ hg_rgba(0x25252B, 1), hg_rgba(0x17171B, 1) ] : @[ hg_rgba(0xFFFFFF, 1), hg_rgba(0xF4F4F7, 1) ]);
    CGContextDrawLinearGradient(c, g, r.origin, CGPointMake(r.origin.x + r.size.width * 0.7, CGRectGetMaxY(r)), kCGGradientDrawsAfterEndLocation);
    CGGradientRelease(g);
}
// Lets whatever was drawn in the open transparency layer fade out between y0 and y1.
static inline void ch_fade_mask(CGContextRef c, CGFloat y0, CGFloat y1) {
    CGContextSetBlendMode(c, kCGBlendModeDestinationIn);
    CGGradientRef g = hg_gradient(@[ hg_black(1), hg_black(0) ]);
    CGContextDrawLinearGradient(c, g, CGPointMake(0, y0), CGPointMake(0, y1), kCGGradientDrawsBeforeStartLocation | kCGGradientDrawsAfterEndLocation);
    CGGradientRelease(g);
}

// ---- Hits and controls ----
static inline BOOL ch_same(ChHit h, int act, NSInteger arg) { return h.act == act && h.arg == arg; }
static inline void ch_hit(HexChView *v, CGContextRef c, CGRect r, int act, NSInteger arg) {
    if (c || v->nhits >= CH_MAX_HITS) return;
    if (!CGRectIsNull(v->clip)) r = CGRectIntersection(r, v->clip);
    if (!CGRectIsEmpty(r)) v->hits[v->nhits++] = (ChHit){ r, act, arg };
}
static inline ChHit ch_hit_at(HexChView *v, CGPoint p) {
    for (int i = v->nhits - 1; i >= 0; i--) if (CGRectContainsPoint(v->hits[i].r, p)) return v->hits[i];
    return (ChHit){ CGRectZero, CH_A_NONE, 0 };
}
static inline CGRect ch_rect_of(HexChView *v, int act, NSInteger arg) {
    for (int i = v->nhits - 1; i >= 0; i--) if (ch_same(v->hits[i], act, arg)) return v->hits[i].r;
    return CGRectZero;
}
static inline HgTouch ch_touch(HexChView *v, int act, NSInteger arg, BOOL on) {
    return (HgTouch){ ch_same(v->hover, act, arg), ch_same(v->press, act, arg) && ch_same(v->hover, act, arg), on };
}
enum { CH_ON = 1, CH_OFF = 2, CH_DANGER = 4, CH_OK = 8, CH_TIGHT = 16 };
static inline CGFloat ch_btn_w(NSString *ic, NSString *t, CGFloat sz, int kind, int fl) {
    CGFloat tw = ch_tw(t, sz, kind == HG_SOLID ? CH_SEMI : CH_MED);
    return tw + (fl & CH_TIGHT ? 18 : 24) + (ic ? 14 + (tw > 0 ? 6 : 0) : 0);
}
static inline void ch_btn(HexChView *v, CGContextRef c, CGRect r, int act, NSInteger arg, int kind, NSString *ic, NSString *t, CGFloat sz, int fl) {
    if (!(fl & CH_OFF)) ch_hit(v, c, r, act, arg);
    if (!c) return;
    HgTouch at = fl & CH_OFF ? (HgTouch){ 0 } : ch_touch(v, act, arg, fl & CH_ON);
    CGFloat rad = r.size.height / 2, mid = CGRectGetMidY(r);
    NSColor *ink = fl & CH_OFF ? ch_ink(v, 0.26) : hg_control_ink(kind, at, NO, v->dark);
    if ((fl & CH_DANGER) && at.hover) {
        hg_fill(c, r, rad, hg_rgba(HG_RED, (v->dark ? 0.22 : 0.13) + 0.1 * at.press));
        ink = hg_rgba(v->dark ? 0xFF6961 : 0xB00011, 1);
    } else if (!(fl & CH_OFF)) hg_draw_control(c, r, rad, kind, at, v->dark);
    NSColor *icInk = fl & CH_OK ? ch_check_ink(kind == HG_SOLID ? v->dark : !v->dark) : ink;
    int w = kind == HG_SOLID ? CH_SEMI : CH_MED;
    CGFloat pt = ic && [ic isEqualToString:@"xmark"] ? sz - 2 : sz - 0.5;
    if (!t.length) { ch_icon(c, ic, fmin(13.5, r.size.height * 0.46) + ([ic isEqualToString:@"xmark"] ? -2.5 : 0), CGRectGetMidX(r), mid, icInk); return; }
    CGFloat iw = ic ? 20 : 0, tw = fmin(ch_tw(t, sz, w), r.size.width - iw - 12);
    CGFloat x = round(CGRectGetMidX(r) - (iw + tw) / 2);
    if (ic) ch_icon(c, ic, fmin(pt, 13), x + 7, mid, icInk);
    ch_t(c, t, sz, w, x + iw, mid, tw + 1, -1, ink);
}
#define ch_ibtn(v, c, r, act, arg, ic, fl) ch_btn(v, c, r, act, arg, HG_QUIET, ic, nil, 13, fl)

static inline BOOL ch_is_sheet_pane(int i) { return i == CH_P_RAIL || i == CH_P_INSP || i == CH_P_DETAILS || i == CH_P_SHEET; }
// Drawn glass where there is no window to composite real glass.
static inline void ch_glass_standin(HexChView *v, CGContextRef c, int i, CGRect r, CGFloat rad) {
    BOOL d = v->dark, sheet = ch_is_sheet_pane(i);
    if (i >= CH_P_UNDO) { hg_draw_sheet(c, r, rad, d); return; }
    BOOL over = (i == CH_P_INSP && v->L.inspOverlay) || (i == CH_P_RAIL && v->L.railOverlay) || i == CH_P_DETAILS;
    CGContextSaveGState(c);
    CGMutablePathRef out = CGPathCreateMutable();
    CGPathRef hole = hg_squircle(r, rad);
    CGPathAddRect(out, NULL, CGRectInset(r, -60, -60)); CGPathAddPath(out, NULL, hole);
    CGContextAddPath(c, out); CGContextEOClip(c);
    CGPathRelease(out); CGPathRelease(hole);
    ch_shadow(c, r, rad, sheet ? 20 : 12, (d ? 0.36 : 0.10) * (sheet ? 1 : 0.8), hg_black(1));
    CGContextRestoreGState(c);
    NSColor *fill = d ? (sheet ? hg_rgba(0x26262B, over ? 0.96 : 0.9) : hg_white(0.08)) : hg_white(sheet ? (over ? 0.96 : 0.78) : 0.92);
    hg_fill(c, r, rad, fill);
    hg_stroke(c, r, rad, 0.5, hg_ink(d, d ? 0.16 : 0.12));
}
// Places pane `i`. True when the caller should paint or plan what is on it.
static inline BOOL ch_plate(HexChView *v, CGContextRef c, int i, CGRect r, CGFloat rad) {
    r = ch_R(round(r.origin.x), round(r.origin.y), round(r.size.width), round(r.size.height));
    v->L.plates[i] = r; v->L.pr[i] = rad;
    if (CGRectIsEmpty(r)) return NO;
    ch_hit(v, c, r, CH_A_BLOCK, i);
    if (!c) return YES;
    if (v->only == CH_ONLY_ALL) ch_glass_standin(v, c, i, r, rad);
    return v->only == CH_ONLY_ALL || v->only == i;
}
static inline BOOL ch_base(HexChView *v, CGContextRef c) { return !c || v->only == CH_ONLY_ALL || v->only == CH_ONLY_BASE; }
static inline CGRect ch_in(CGRect plate, CGFloat x) { return ch_R(x, plate.origin.y + CH_PLATE_IN, CH_ITEM, CH_ITEM); }
// Starts a clipped scroll region; the caller draws from y - returned offset and closes with ch_sc_end.
static inline CGFloat ch_sc_begin(HexChView *v, CGContextRef c, int s, CGRect clip) {
    v->L.scClip[s] = clip; v->outer = v->clip; v->clip = clip; v->scroll[s] = fmax(0, v->scroll[s]);
    if (c) { CGContextSaveGState(c); CGContextClipToRect(c, clip); }
    return v->scroll[s];
}
static inline void ch_sc_end(HexChView *v, CGContextRef c, int s, CGFloat content) {
    CGRect clip = v->L.scClip[s];
    CGFloat mx = v->L.scMax[s] = fmax(0, ceil(content - clip.size.height));
    if (v->scroll[s] > mx) { v->scroll[s] = mx; v->replan = YES; }
    v->clip = v->outer;
    if (!c) return;
    if (mx > 0 && s != CH_SC_GRID) {
        CGFloat h = fmax(20, clip.size.height * clip.size.height / content), y = clip.origin.y + (clip.size.height - h) * v->scroll[s] / mx;
        hg_fill(c, ch_R(CGRectGetMaxX(clip) - 4, y + 2, 3, h - 4), 1.5, ch_ink(v, 0.22));
    }
    CGContextRestoreGState(c);
}

// ---- State helpers ----
static inline double ch_now(HexChView *v) { return v->fixedNow > 0 ? v->fixedNow : CACurrentMediaTime(); }
static inline int64_t ch_wall(HexChView *v) { return v->fixedWall ?: (int64_t)(NSDate.date.timeIntervalSince1970 * 1000); }
static inline ChItem *ch_sel(HexChView *v) { return v->selIdx >= 0 && v->selIdx < (NSInteger)v->list.count ? v->list[v->selIdx] : nil; }
static inline ChItem *ch_find(HexChView *v, NSString *ident) { for (ChItem *it in v->items) if ([it->ident isEqualToString:ident]) return it; return nil; }
static inline NSInteger ch_index(HexChView *v, NSString *ident) {
    for (NSUInteger i = 0; ident && i < v->list.count; i++) if ([v->list[i]->ident isEqualToString:ident]) return (NSInteger)i;
    return -1;
}
static inline BOOL ch_copied(HexChView *v, ChItem *it) {
    return [v->copiedId isEqualToString:it->ident] || (it->kind == CH_OCR && [v->ocrCopiedId isEqualToString:it->ident]);
}
static inline BOOL ch_ocr_copied(HexChView *v, ChItem *it) { return [v->ocrCopiedId isEqualToString:it->ident]; }
static inline NSString *ch_when(HexChView *v, ChItem *it) { return [NSString stringWithFormat:@"%@ · %@", ch_fmt_day(it->atMs, ch_wall(v)), it->clock]; }
// The ring belongs to the inspector: with it closed no tile is marked.
static inline BOOL ch_ring(HexChView *v, NSInteger i) { return v->L.insp && !v->expanded && i == v->selIdx; }
static inline NSString *ch_placeholder(HexChView *v) { return ch_ocr_mode(v->cfg) == CH_OCR_INDEXED ? @"Search & OCR…" : @"Search captures…"; }
static inline NSString *ch_ocr_stats(ChItem *it) { return [NSString stringWithFormat:@"%@ · %@", ch_plural(it->chars, @"char", @"chars"), ch_plural(it->lines, @"line", @"lines")]; }

// ---- Layout of the frame ----
static inline CGFloat ch_chip_w(HexChView *v, int f, BOOL compact) {
    CGFloat w = ch_tw(ch_filter_label(f, compact), 13, CH_MED) + (compact ? 18 : 22);
    return compact ? w : w + 5 + ch_tw([@(v->fcount[f]) stringValue], 11, CH_MED);
}
static inline CGFloat ch_chips_w(HexChView *v, BOOL compact) {
    int n = ch_filter_count(v->cfg);
    CGFloat w = 2 * CH_PLATE_IN + 2 * (n - 1);
    for (int f = 0; f < n; f++) w += ch_chip_w(v, f, compact);
    return w;
}
static inline CGFloat ch_left_edge(HexChView *v) { return v->trafficRight > 0 ? v->trafficRight + 12 : CH_INSET; }
static inline void ch_frame(HexChView *v) {
    ChLayout *L = &v->L;
    memset(L, 0, sizeof *L);
    CGFloat W = v.bounds.size.width, H = v.bounds.size.height;
    L->win = CGSizeMake(W, H);
    BOOL sel = ch_sel(v) != nil;
    if (v->expanded && !sel) v->expanded = NO;
    CGFloat left = 0, right = 0;
    if (v->expanded) {
        L->rail = v->railOn && W >= 920;
        if (L->rail) left = CH_RAIL_W + CH_INSET + 6;
    } else {
        L->railOverlay = W < 720 && v->railForced;
        L->rail = W >= 720 ? v->railOn : L->railOverlay;
        L->insp = v->inspOn && sel && W >= 680;
        L->inspOverlay = L->insp && W < 920;
        if (L->rail && !L->railOverlay) left = CH_RAIL_W + CH_INSET + 6;
        if (L->insp && !L->inspOverlay) right = CH_INSP_W + CH_INSET + 6;
    }
    L->pane = ch_R(left, 0, W - left - right, H);
    CGFloat pw = L->pane.size.width;
    if (v->expanded) { L->narrow = pw < 700; return; }
    BOOL docked = L->rail && !L->railOverlay, toggle = !L->insp && sel && W >= 680;
    L->topBar = !docked || toggle;
    L->bar = L->pane;
    if (L->inspOverlay) L->bar.size.width -= CH_INSP_W + CH_INSET; // controls stay clear of an overlaid inspector
    CGFloat bw = L->bar.size.width;
    if (!docked) {
        L->compact = bw < 760;
        L->searchCircle = bw < 980 && !v->searchFocus && !v->query.length;
        CGFloat r = (L->searchCircle ? CH_PLATE : 190) + (toggle ? CH_PLATE + CH_PLATE_GAP : 0), l = ch_left_edge(v) + CH_PLATE;
        if (!L->compact && l + r + ch_chips_w(v, NO) + 2 * CH_PLATE_GAP + CH_INSET > bw) L->compact = YES;
        L->wrap = bw < 600 || (!L->searchCircle && bw < 780) || l + r + ch_chips_w(v, YES) + 2 * CH_PLATE_GAP + CH_INSET > bw;
    }
    L->top = L->topBar ? CH_INSET + CH_PLATE + (L->wrap ? CH_PLATE + 6 : 0) + 10 : 0;
    L->padX = pw < 420 ? 12 : 16;
    L->cols = ch_cols(pw);
    L->tileW = floor((pw - 2 * L->padX - (L->cols - 1) * CH_GRID_GAP) / L->cols);
    L->tileH = fmax(CH_TILE_MIN_H, round(L->tileW / CH_TILE_RATIO));
    L->headH = (L->topBar ? 6 : 14) + 20 + 14;
}

// Stacks days, bursts, and rows. Tile rects are in content coordinates.
static inline CGRect *ch_tiles(HexChView *v) { return (CGRect *)v->tileBuf.mutableBytes; }
static inline void ch_grid(HexChView *v) {
    ChLayout *L = &v->L;
    v->tileBuf.length = sizeof(CGRect) * MAX(v->list.count, 1ul);
    CGRect *ts = ch_tiles(v);
    CGFloat y = L->top, x0 = L->pane.origin.x + L->padX, slack = L->pane.size.width - 2 * L->padX - L->cols * L->tileW - (L->cols - 1) * CH_GRID_GAP;
    for (ChDay *d in v->days) {
        d->y = y; y += L->headH + 4;
        for (ChBurst *b in d->bursts) {
            b->y = y;
            if (d->bursts.count > 1) y += 24;
            for (NSUInteger i = b->range.location; i < NSMaxRange(b->range); i += L->cols) {
                BOOL snip = NO;
                for (NSUInteger k = 0; k < (NSUInteger)L->cols && i + k < NSMaxRange(b->range); k++) {
                    CGFloat x = x0 + k * (L->tileW + CH_GRID_GAP) + (L->cols > 1 ? floor(slack * k / (L->cols - 1)) : 0);
                    ts[i + k] = CGRectMake(x, y, L->tileW, L->tileH);
                    snip |= v->list[i + k]->snippet.length > 0;
                }
                y += L->tileH + CH_CAP_H + (snip ? CH_SNIP_H : 0) + CH_GRID_GAP;
            }
            y -= CH_GRID_GAP; b->bottom = y;
            if (b != d->bursts.lastObject) y += 16;
        }
        d->bottom = y;
        y += d == v->days.lastObject ? 8 : 24;
    }
    L->contentH = y + 32;
    L->scMax[CH_SC_GRID] = v->list.count ? fmax(0, L->contentH - L->win.height) : 0;
    L->scClip[CH_SC_GRID] = L->pane;
    v->scroll[CH_SC_GRID] = fmin(fmax(0, v->scroll[CH_SC_GRID]), L->scMax[CH_SC_GRID]);
}

// ---- Tiles ----
static inline void ch_media_draw(CGContextRef c, HexChView *v, ChItem *it, ChThumb *t, CGRect r, BOOL fit, CGFloat pad, BOOL soft) {
    if (!c) return;
    hg_fill(c, r, 0, ch_ink(v, 0.06));
    if (!t) { ch_icon(c, ch_filter_icon(it->kind + 1), 20, CGRectGetMidX(r), CGRectGetMidY(r), ch_ink(v, 0.25)); return; }
    CGSize s = ch_cg_size(t->img);
    id img = soft ? (ch_thumb_soft(t) ?: t->img) : t->img;
    if (!fit) { ch_img(c, img, ch_aspect(s, r, YES)); return; }
    ch_img(c, t->cover, ch_aspect(ch_cg_size(t->cover), r, YES));
    hg_fill(c, r, 0, hg_black(0.26));
    CGRect f = ch_aspect(s, CGRectInset(r, pad, pad), NO);
    if (pad > 0) ch_shadow(c, f, 2, 12, 0.34, hg_black(0.5));
    ch_img(c, img, f);
}
static inline void ch_badge(CGContextRef c, CGRect tile, CGPoint at, BOOL light, NSString *ic, NSString *lead, NSString *sub) {
    CGFloat w1 = ch_tw(lead, 11, CH_MED), w2 = ch_tw(sub, 11, CH_MED);
    CGFloat w = 2 * kBadgePadX + w1 + (ic ? 12 + (w1 > 0 ? kBadgeGap : 0) : 0) + (sub ? 2 * kBadgeGap + kBadgeDot + w2 : 0);
    w = fmin(w, tile.size.width - 2 * kCornerInset);
    CGRect r = CGPointEqualToPoint(at, CGPointZero) ? ch_R(round(CGRectGetMidX(tile) - w / 2), CGRectGetMaxY(tile) - kCornerInset - kBadgeH, w, kBadgeH)
                                                    : ch_R(tile.origin.x + at.x, tile.origin.y + at.y, w, kBadgeH);
    hg_fill(c, r, 9, light ? hg_rgba(HG_PRIMARY, 0.92) : hg_rgba(HG_SMOKE, 0.82));
    hg_stroke(c, r, 9, 0.5, light ? hg_black(0.14) : hg_white(0.16));
    NSColor *ink = light ? hg_rgba(HG_DARK_INK, 1) : hg_white(HG_INK);
    CGFloat x = r.origin.x + kBadgePadX, mid = CGRectGetMidY(r);
    if (ic) { ch_icon(c, ic, 9.5, x + 6, mid, ink); x += 12 + kBadgeGap; }
    ch_t(c, lead, 11, light ? CH_SEMI : CH_MED, x, mid, CGRectGetMaxX(r) - x - kBadgePadX + 1, -1, ink);
    if (!sub) return;
    x += w1 + kBadgeGap;
    hg_fill(c, ch_R(x, mid - 1, kBadgeDot, kBadgeDot), 1, hg_white(0.66));
    x += kBadgeDot + kBadgeGap;
    ch_t(c, sub, 11, CH_MED, x, mid, CGRectGetMaxX(r) - x - kBadgePadX + 1, -1, hg_white(HG_INK_2));
}
static inline void ch_ocr_body(CGContextRef c, HexChView *v, ChItem *it, CGRect r) {
    BOOL small = r.size.width < 190, d = v->dark;
    CGFloat px = small ? 11 : 14, x = r.origin.x + px, y = r.origin.y + (small ? 10 : 13), w = r.size.width - 2 * px;
    ch_icon(c, CH_IC_OCR, 10, x + 6, y + 6, hg_ink(d, CH_MUTED));
    ch_t(c, it->conflict ? @"Text only · rescued" : @"Text only", 10.5, CH_SEMI, x + 17, y + 6, w - 17, -1, hg_ink(d, CH_MUTED));
    CGRect box = ch_R(x, y + 19, w, CGRectGetMaxY(r) - (small ? 24 : 28) - (y + 19));
    NSString *s = it->ocr.length > 600 ? [it->ocr substringWithRange:[it->ocr rangeOfComposedCharacterSequencesForRange:NSMakeRange(0, 600)]] : it->ocr;
    CGFloat sz = it->mono ? (small ? 9.5 : 10.5) : (small ? 11 : 12);
    NSAttributedString *a = ch_attr(s, sz, it->mono ? CH_MONO : CH_REG, 1.45, hg_ink(d, it->mono ? HG_INK_2 : HG_INK), v->terms, NO);
    CGContextSaveGState(c); CGContextClipToRect(c, box); CGContextBeginTransparencyLayerWithRect(c, box, NULL);
    ch_para(c, a, box.origin.x, box.origin.y, w, box.size.height);
    ch_fade_mask(c, box.origin.y + box.size.height * 0.68, CGRectGetMaxY(box));
    CGContextEndTransparencyLayer(c); CGContextRestoreGState(c);
}
// The hovered card, softened once per size and theme.
static inline id ch_ocr_soft(HexChView *v, ChItem *it, CGSize s) {
    NSString *key = [NSString stringWithFormat:@"ocr:%d:%g:%g:%@", v->dark, s.width, s.height, it->ident];
    ChThumb *t = v->media->thumbs[key];
    if (t) { t->used = ++v->media->tick; return t->img; }
    CGContextRef c = ch_bitmap(ceil(s.width), ceil(s.height));
    if (!c) return nil;
    CGRect r = ch_R(0, 0, s.width, s.height);
    CGContextTranslateCTM(c, 0, s.height); CGContextScaleCTM(c, 1, -1);
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:c flipped:YES];
    ch_card_bg(c, r, v->dark); ch_ocr_body(c, v, it, r);
    [NSGraphicsContext restoreGraphicsState];
    id img = CFBridgingRelease(CGBitmapContextCreateImage(c));
    CGContextRelease(c);
    CIImage *ci = [[[CIImage imageWithCGImage:ch_cg(img)] imageByClampingToExtent] imageByApplyingGaussianBlurWithSigma:kActionBlur];
    t = [ChThumb new];
    t->img = CFBridgingRelease([ch_ci() createCGImage:ci fromRect:r]);
    ch_media_put(v->media, key, t, NO);
    return t->img;
}
static inline CGPoint ch_ctr(CGRect r) { return CGPointMake(CGRectGetMidX(r), CGRectGetMidY(r)); }
static inline void ch_tile_acts(ChItem *it, int out[5]) { // top-right, copy, edit, trash, trailing; top-left stays empty
    out[0] = it->kind == CH_SHOT ? CH_A_PIN : it->kind == CH_REC ? CH_A_PLAY : CH_A_EXPAND;
    out[1] = CH_A_COPY; out[2] = it->kind == CH_OCR ? CH_A_SEND : CH_A_EDIT;
    out[3] = CH_A_DELETE; out[4] = it->kind == CH_REC ? CH_A_REVEAL : CH_A_MORE;
}
static inline void ch_tile_overlay(HexChView *v, CGContextRef c, ChItem *it, NSInteger i, CGRect r) {
    ChHover h = ch_hover_geom(r.size);
    ThumbCardLayout g = h.lay;
    int a[5]; ch_tile_acts(it, a);
    CGRect hr[5] = { g.topRightHit, g.copyHit, g.editHit, g.trashHit, g.trailingHit };
    if (!c) { for (int k = 0; k < 5; k++) ch_hit(v, c, ch_hover_rect(h, r, CGRectInset(hr[k], k == 1 ? 0 : 4, 2)), a[k], i); return; }
    CGContextSaveGState(c);
    CGContextTranslateCTM(c, r.origin.x, r.origin.y); CGContextScaleCTM(c, h.k, h.k);
    NSString *tr = it->kind == CH_SHOT ? (it->pinned ? @"pin.fill" : @"pin") : it->kind == CH_REC ? @"play" : CH_IC_EXPAND;
    HgTouch t = ch_touch(v, a[0], i, NO);
    if (it->kind == CH_SHOT && it->pinned) {
        CGPoint p = ch_ctr(hr[0]);
        hg_draw_control(c, ch_R(p.x - 14, p.y - 14, 28, 28), 14, HG_SOLID, t, YES);
        ch_icon(c, tr, 12, p.x, p.y, hg_control_ink(HG_SOLID, t, NO, YES));
    } else hg_draw_puck(c, ch_ctr(hr[0]), kCornerFace, tr, a[0] == CH_A_PIN ? 12 : 11.5, NSFontWeightMedium, t, NO);
    BOOL done = ch_copied(v, it);
    t = ch_touch(v, a[1], i, NO);
    CGFloat k = (1 - hg_press_scale(t.press)) / 2;
    CGRect f = CGRectInset(g.copyFace, g.copyFace.size.width * k, g.copyFace.size.height * k);
    hg_draw_control(c, f, 16, HG_SOLID, t, YES);
    NSString *lbl = done ? @"Copied" : @"Copy";
    CGFloat lw = hg_text_w(lbl, HG_F_STRONG), x = round(CGRectGetMidX(f) - (22 + lw) / 2), mid = CGRectGetMidY(f);
    NSColor *ink = hg_control_ink(HG_SOLID, t, NO, YES);
    hg_draw_symbol(c, done ? @"checkmark" : @"doc.on.doc", 12, NSFontWeightSemibold, x + 7, mid, done ? hg_rgba(0x1B8F45, 1) : ink);
    hg_text(c, lbl, HG_F_STRONG, x + 22, mid, lw + 1, -1, ink);
    t = ch_touch(v, a[2], i, NO);
    CGFloat s = kEditFace * hg_press_scale(t.press);
    hg_draw_control(c, ch_R(g.editCenter.x - s / 2, g.editCenter.y - s / 2, s, s), s / 2, HG_SOLID, t, YES);
    ch_icon(c, ch_edit_icon(it->kind), 12.5, g.editCenter.x, g.editCenter.y, hg_control_ink(HG_SOLID, t, NO, YES));
    hg_draw_puck(c, ch_ctr(hr[3]), kCornerFace, @"trash", 12, NSFontWeightMedium, ch_touch(v, a[3], i, NO), YES);
    BOOL more = a[4] == CH_A_MORE;
    hg_draw_puck(c, ch_ctr(hr[4]), kCornerFace, more ? @"ellipsis" : @"folder", more ? 13 : 12, NSFontWeightMedium, ch_touch(v, a[4], i, NO), NO);
    CGContextRestoreGState(c);
}
static inline void ch_tile(HexChView *v, CGContextRef c, NSInteger i, CGRect r) {
    ChItem *it = v->list[i];
    BOOL hot = [v->hoverId isEqualToString:it->ident] || [v->hoverId2 isEqualToString:it->ident];
    ch_hit(v, c, ch_R(r.origin.x, r.origin.y, r.size.width, r.size.height + CH_CAP_H), CH_A_TILE, i);
    if (c) {
        if (ch_ring(v, i)) ch_shadow(c, r, CH_TILE_R, 18, 0.24, ch_bg(v->dark, 1));
        else if (!v->dark) ch_shadow(c, r, CH_TILE_R, 4, 0.10, ch_bg(NO, 1));
        CGContextSaveGState(c); hg_clip(c, r, CH_TILE_R);
        if (it->kind == CH_OCR) {
            ch_card_bg(c, r, v->dark);
            if (hot) ch_img(c, ch_ocr_soft(v, it, r.size), r); else ch_ocr_body(c, v, it, r);
        } else {
            ChThumb *t = ch_media_get(v->media, it, NO);
            ch_media_draw(c, v, it, t, r, ch_needs_blur(it->px), 6, hot);
        }
        if (hot) hg_fill(c, r, 0, hg_black(0.35));
        hg_stroke(c, r, CH_TILE_R, 0.5, ch_ink(v, hot && !v->dark ? 0.2 : HG_HAIR));
        if (!hot) {
            if (it->kind == CH_REC) ch_badge(c, r, CGPointZero, NO, it->audio == 1 ? @"speaker.wave.2.fill" : nil,
                                             it->durMs ? ch_fmt_dur(round(it->durMs / 1000.0)) : @"Video", it->bytes ? ch_fmt_size(it->bytes, YES) : nil);
            if (it->kind == CH_ANN) ch_badge(c, r, CGPointZero, NO, nil, @"Annotation", nil);
            if (it->kind == CH_OCR) ch_badge(c, r, CGPointZero, NO, CH_IC_OCR, @"OCR", ch_plural(it->chars, @"char", @"chars"));
            if (it->kind == CH_REC && it->sidecar) ch_badge(c, r, CGPointMake(8, 8), NO, @"square.3.layers.3d", @"", nil);
            if (it->snippet.length) ch_badge(c, r, CGPointMake(8, 8), YES, CH_IC_OCR, @"OCR", nil);
        }
        CGContextRestoreGState(c);
    }
    if (hot) ch_tile_overlay(v, c, it, i, r);
    if (!c) return;
    if (ch_ring(v, i)) hg_stroke(c, CGRectInset(r, -2, -2), CH_TILE_R + 2, 2, ch_ink(v, HG_INK));
    CGFloat mid = CGRectGetMaxY(r) + 13, right = CGRectGetMaxX(r) - 7;
    ch_t(c, it->clock, 11.5, CH_REG, r.origin.x + 2, mid, r.size.width - 40, -1, ch_ink(v, HG_INK_2));
    if (it->pinned) { ch_icon(c, @"pin.fill", 10, right, mid, ch_ink(v, HG_INK_2)); right -= 16; }
    if (it->priv) ch_icon(c, @"lock.fill", 9, right, mid, ch_ink(v, CH_MUTED));
    if (it->snippet.length) ch_marked(it->snippet, r.origin.x + 2, mid + 17, r.size.width - 4, ch_ink(v, CH_MUTED), v->terms);
}

static inline void ch_day_head(HexChView *v, CGContextRef c, ChDay *d, CGFloat y, BOOL stuck) {
    ChLayout *L = &v->L;
    CGFloat x = L->pane.origin.x, w = L->pane.size.width, pad = L->topBar ? 6 : 14, h = L->headH;
    if (stuck) { // solid behind the title, then easing out: no seam against the band above
        CGFloat solid = pad + 22;
        hg_fill(c, ch_R(x, y - 1, w, solid + 1), 0, ch_bg(v->dark, 1));
        CGContextSaveGState(c); CGContextClipToRect(c, ch_R(x, y + solid, w, h - solid + 10));
        NSMutableArray *st = [NSMutableArray new];
        for (int k = 0; k <= 8; k++) [st addObject:ch_bg(v->dark, 1 - hg_ease(k / 8.0))];
        CGGradientRef g = hg_gradient(st);
        CGContextDrawLinearGradient(c, g, CGPointMake(0, y + solid), CGPointMake(0, y + h + 10), 0);
        CGGradientRelease(g); CGContextRestoreGState(c);
    }
    CGFloat mid = y + pad + 10;
    ch_t(c, d->label, 15, CH_SEMI, x + L->padX, mid, w / 2, -1, ch_ink(v, HG_INK));
    ch_t(c, ch_captures(d->range.length), 11.5, CH_MED, x + w / 2, mid + 1, w / 2 - L->padX, 1, ch_ink(v, CH_MUTED));
}
static inline void ch_gallery(HexChView *v, CGContextRef c) {
    if (!ch_base(v, c)) return;
    ChLayout *L = &v->L;
    CGFloat sc = v->scroll[CH_SC_GRID], x = L->pane.origin.x, w = L->pane.size.width;
    CGRect view = ch_R(x, L->top, w, L->win.height - L->top);
    CGRect *ts = ch_tiles(v);
    v->clip = view;
    if (c) { CGContextSaveGState(c); CGContextClipToRect(c, view); }
    ChDay *stuck = nil; CGFloat stuckY = L->top;
    for (ChDay *d in v->days) {
        if (d->y - sc > L->win.height) break;
        if (d->bottom - sc < L->top) continue;
        if (d->y - sc < L->top) { stuck = d; stuckY = fmin(L->top, d->bottom - sc - L->headH); }
        else if (c) ch_day_head(v, c, d, d->y - sc, NO);
        for (ChBurst *b in d->bursts) {
            if (b->bottom - sc < L->top - 10 || b->y - sc > L->win.height) continue;
            if (c && d->bursts.count > 1) {
                NSString *tm = v->list[b->range.location]->clock, *n = ch_captures(b->range.length);
                CGFloat lx = x + L->padX, mid = b->y - sc + 8, tw = ch_tw(tm, 11.5, CH_MED), nw = ch_tw(n, 11.5, CH_REG);
                ch_t(c, tm, 11.5, CH_MED, lx, mid, 200, -1, ch_ink(v, HG_INK_2)); lx += tw + 8;
                ch_t(c, n, 11.5, CH_REG, lx, mid, 200, -1, ch_ink(v, CH_MUTED)); lx += nw + 8;
                ch_hair(c, v, lx, mid, x + w - L->padX - lx);
            }
            for (NSUInteger i = b->range.location; i < NSMaxRange(b->range); i++) {
                CGRect r = CGRectOffset(ts[i], 0, -sc);
                if (CGRectGetMaxY(r) + 40 > L->top && r.origin.y < L->win.height + 10) ch_tile(v, c, (NSInteger)i, r);
            }
        }
    }
    if (stuck) {
        if (c) ch_day_head(v, c, stuck, stuckY, YES);
        else ch_hit(v, c, ch_R(x, stuckY, w, L->headH - 12), CH_A_NONE, 0);
    }
    CGFloat mx = L->scMax[CH_SC_GRID];
    if (c && mx > 0 && (v->snap ? sc > 0 : v->scrolledAt > 0)) {
        CGFloat track = view.size.height - 8, h = fmax(32, track * L->win.height / L->contentH);
        hg_fill(c, ch_R(x + w - 7, L->top + 4 + (track - h) * sc / mx, 4, h), 2, ch_ink(v, 0.25));
    }
    if (c) CGContextRestoreGState(c);
    v->clip = CGRectNull;
}

// ---- Rail ----
static inline void ch_search(HexChView *v, CGContextRef c, CGRect r, BOOL well) {
    CGFloat mid = CGRectGetMidY(r), lx = r.origin.x + (well ? 30 : 33), rx = CGRectGetMaxX(r) - (v->query.length ? 30 : 10);
    v->L.field = ch_R(lx, mid - 8.5, rx - lx, 17);
    ch_hit(v, c, r, CH_A_SEARCH, 0);
    if (well) ch_well(c, v, r, HG_ROW_R);
    if (v->searchFocus) ch_stroke(c, r, well ? HG_ROW_R : r.size.height / 2, 1.5, ch_ink(v, CH_MUTED));
    ch_icon(c, @"magnifyingglass", 12.5, r.origin.x + (well ? 16 : 18), mid, ch_ink(v, CH_MUTED));
    if (v->snap) {
        NSString *ph = !well && ch_ocr_mode(v->cfg) != CH_OCR_INDEXED ? @"Search…" : ch_placeholder(v);
        ch_t(c, v->query.length ? v->query : ph, 12.5, CH_REG, lx + 2, mid, rx - lx, -1, ch_ink(v, v->query.length ? HG_INK : CH_MUTED));
    }
    if (v->query.length) ch_ibtn(v, c, ch_R(CGRectGetMaxX(r) - 27, mid - 10, 20, 20), CH_A_CLEAR, 0, @"xmark", 0);
}
static inline void ch_nav(HexChView *v, CGContextRef c, CGRect r, int act, NSInteger arg, BOOL on, NSString *ic, NSString *t, NSInteger n) {
    ch_hit(v, c, r, act, arg);
    if (!c) return;
    HgTouch at = ch_touch(v, act, arg, on);
    hg_draw_control(c, r, 9, HG_QUIET, at, v->dark);
    NSColor *ink = hg_control_ink(HG_QUIET, at, YES, v->dark);
    NSString *cnt = [@(n) stringValue];
    CGFloat mid = CGRectGetMidY(r), x = r.origin.x + 8, cw = ch_tw(cnt, 11, CH_REG);
    if (ic) { ch_icon(c, ic, 12.5, x + 8, mid, ink); x += 24; }
    ch_t(c, t, 12.5, on ? CH_MED : CH_REG, x, mid, CGRectGetMaxX(r) - 16 - cw - x, -1, ink);
    ch_t(c, cnt, 11, CH_REG, CGRectGetMaxX(r) - 8 - 40, mid, 40, 1, on ? [ink colorWithAlphaComponent:ink.alphaComponent * 0.78] : ch_ink(v, CH_MUTED));
}
static inline NSString *ch_ocr_status(ChConfig cfg) {
    int m = ch_ocr_mode(cfg);
    return m == CH_OCR_INDEXED ? (ch_has(cfg, CH_CFG_OCR_INDEXING) ? @"OCR indexing…" : @"OCR indexed") : m ? @"OCR on-demand" : @"OCR off";
}
static inline void ch_rail(HexChView *v, CGContextRef c) {
    CGRect r = ch_R(CH_INSET, CH_INSET, CH_RAIL_W, v->L.win.height - 2 * CH_INSET);
    if (!v->L.rail || !ch_plate(v, c, CH_P_RAIL, r, HG_POP_R)) return;
    CGFloat x = r.origin.x + 8, w = r.size.width - 16;
    ch_ibtn(v, c, ch_R(CGRectGetMaxX(r) - 38, v->trafficY - 13, 26, 26), CH_A_RAIL, 0, @"sidebar.left", 0);
    ch_search(v, c, ch_R(x, 52, w, 30), YES);
    CGFloat foot = CGRectGetMaxY(r) - 74;
    CGRect clip = ch_R(r.origin.x, 90, r.size.width, foot - 96);
    CGFloat y0 = clip.origin.y + 2 - ch_sc_begin(v, c, CH_SC_RAIL, clip), y = y0, rw = w - 2;
    static NSString *const heads[] = { @"Library", @"Source", @"Jump to day" }, *const srcs[] = { @"Everything", @"Private archive", @"Saved files", @"Pinned" };
    for (int s = 0; s < 3; s++) {
        NSInteger n = s == 0 ? ch_filter_count(v->cfg) : s == 1 ? 4 : (NSInteger)v->days.count;
        if (!n) break;
        ch_t(c, heads[s], 10.5, CH_SEMI, x + 8, y + 7, rw, -1, ch_ink(v, CH_MUTED));
        y += 18;
        for (NSInteger k = 0; k < n; k++, y += 30) {
            CGRect row = ch_R(x, y, rw, 29);
            if (!CGRectIntersectsRect(row, clip)) continue;
            if (s == 0) ch_nav(v, c, row, CH_A_FILTER, k, v->filter == k, ch_filter_icon((int)k), ch_filter_label((int)k, 0), v->fcount[k]);
            else if (s == 1) ch_nav(v, c, row, CH_A_SOURCE, k, v->source == k, nil, srcs[k], v->scount[k]);
            else ch_nav(v, c, row, CH_A_JUMP, k, NO, nil, v->days[k]->label, (NSInteger)v->days[k]->range.length);
        }
        y += 12;
    }
    ch_sc_end(v, c, CH_SC_RAIL, y - y0 - 8);
    ch_hair(c, v, x, foot, w);
    CGFloat fx = x + 6, fw = w - 12;
    NSString *days = [NSString stringWithFormat:@"%llud", (unsigned long long)v->cfg.days];
    ch_t(c, ch_fmt_quota(v->cfg.used, v->cfg.cap), 10.5, CH_REG, fx, foot + 16, fw - 34, -1, ch_ink(v, CH_MUTED));
    ch_t(c, days, 10.5, CH_REG, fx + fw - 40, foot + 16, 40, 1, ch_ink(v, CH_MUTED));
    ch_fill(c, ch_R(fx, foot + 29, fw, 3), 1.5, ch_ink(v, 0.18));
    if (v->cfg.cap && v->cfg.used) ch_fill(c, ch_R(fx, foot + 29, fmax(3, fw * hg_unit((double)v->cfg.used / v->cfg.cap)), 3), 1.5, ch_ink(v, HG_INK_2));
    CGFloat my = foot + 50;
    ch_fill(c, ch_R(fx, my - 3, 6, 6), 3, ch_ocr_mode(v->cfg) == CH_OCR_INDEXED ? hg_rgba(HG_GREEN, 1) : ch_ink(v, HG_INK_3));
    ch_t(c, ch_ocr_status(v->cfg), 10.5, CH_REG, fx + 11, my, fw - 60, -1, ch_ink(v, CH_MUTED));
    ch_ibtn(v, c, ch_R(fx + fw - 46, my - 11, 22, 22), CH_A_SETTINGS, 0, @"gearshape", 0);
    ch_ibtn(v, c, ch_R(fx + fw - 22, my - 11, 22, 22), CH_A_KEYS, 0, @"questionmark.circle", 0);
}

// ---- Top bar ----
static inline void ch_circle(HexChView *v, CGContextRef c, int pane, CGFloat x, CGFloat y, int act, NSInteger arg, NSString *ic, int fl) {
    CGRect r = ch_R(x, y, CH_PLATE, CH_PLATE);
    if (ch_plate(v, c, pane, r, 19)) ch_btn(v, c, CGRectInset(r, CH_PLATE_IN, CH_PLATE_IN), act, arg, HG_QUIET, ic, nil, 13, fl);
}
static inline CGFloat ch_center_x(CGRect span, CGFloat lo, CGFloat hi, CGFloat w) { return fmax(lo, fmin(round(CGRectGetMidX(span) - w / 2), hi - w)); }
static inline void ch_topbar(HexChView *v, CGContextRef c) {
    ChLayout *L = &v->L;
    if (!L->topBar) return;
    BOOL docked = L->rail && !L->railOverlay, toggle = !L->insp && ch_sel(v) && L->win.width >= 680;
    CGFloat right = CGRectGetMaxX(L->bar) - CH_INSET;
    if (toggle) { ch_circle(v, c, CH_P_RIGHT, right - CH_PLATE, CH_INSET, CH_A_INSP, 0, @"sidebar.right", 0); right -= CH_PLATE + CH_PLATE_GAP; }
    if (docked) {
        if (c && ch_base(v, c)) ch_t(c, ch_filter_label(v->filter, 2), 13, CH_SEMI, L->pane.origin.x + L->padX, CH_INSET + 19, 300, -1, ch_ink(v, HG_INK_2));
        return;
    }
    CGFloat left = ch_left_edge(v);
    if (!L->railOverlay) ch_circle(v, c, CH_P_LEFT, left, CH_INSET, CH_A_RAIL, 0, @"sidebar.left", 0);
    left += CH_PLATE + CH_PLATE_GAP;
    CGFloat sw = L->searchCircle ? CH_PLATE : fmin(190, right - left);
    if (L->searchCircle) ch_circle(v, c, CH_P_NAV, right - sw, CH_INSET, CH_A_SEARCH, 0, @"magnifyingglass", 0);
    else {
        CGRect r = ch_R(right - sw, CH_INSET, sw, CH_PLATE);
        if (!L->railOverlay && ch_plate(v, c, CH_P_NAV, r, 19)) ch_search(v, c, r, NO);
    }
    CGFloat fw = ch_chips_w(v, L->compact);
    CGRect r = L->wrap ? ch_R(fmax(CH_INSET, round(CGRectGetMidX(L->bar) - fw / 2)), CH_INSET + CH_PLATE + 6, fw, CH_PLATE)
                       : ch_R(ch_center_x(L->bar, left, right - sw - CH_PLATE_GAP, fw), CH_INSET, fw, CH_PLATE);
    if (!ch_plate(v, c, CH_P_MID, r, 19)) return;
    CGFloat x = r.origin.x + CH_PLATE_IN;
    for (int f = 0; f < ch_filter_count(v->cfg); f++) {
        CGRect b = ch_R(x, r.origin.y + CH_PLATE_IN, ch_chip_w(v, f, L->compact), CH_ITEM);
        x += b.size.width + 2;
        ch_hit(v, c, b, CH_A_FILTER, f);
        if (!c) continue;
        BOOL on = v->filter == f;
        HgTouch at = ch_touch(v, CH_A_FILTER, f, on);
        hg_draw_control(c, b, 14, HG_QUIET, at, v->dark);
        NSColor *ink = hg_control_ink(HG_QUIET, at, NO, v->dark);
        NSString *t = ch_filter_label(f, L->compact);
        if (L->compact) { ch_t(c, t, 13, CH_MED, b.origin.x, CGRectGetMidY(b), b.size.width, 0, ink); continue; }
        ch_t(c, t, 13, CH_MED, b.origin.x + 11, CGRectGetMidY(b), 200, -1, ink);
        ch_t(c, [@(v->fcount[f]) stringValue], 11, CH_MED, b.origin.x + 16 + ch_tw(t, 13, CH_MED), CGRectGetMidY(b), 60, -1,
             on ? [ink colorWithAlphaComponent:ink.alphaComponent * 0.78] : ch_ink(v, CH_MUTED));
    }
}
#endif
