// Inline `Always…` rule configurator hanging directly inside the `Sent to …` Annotate island,
// sharing its Liquid Glass shell, side walls, and spring motion (just like annot_send_picker.h).
//   - "When I annotate": 44 pt 2-line scope rows (site subpath/host, terminal folder, primary app,
//     and other visible on-screen apps with cached NSWorkspace icons).
//   - "Send to": 44 pt 2-line destination rows (this session, or project folder's newest session).
//   - Hairline + 44 pt footer with 32 pt buttons: Cancel / Remove rule, and Save rule / Update rule / Done.
//   - Zero NSButton subviews, zero sparkle icons.
#ifndef HEX_ANNOT_ALWAYS_POPOVER_H
#define HEX_ANNOT_ALWAYS_POPOVER_H

#import "annot_send_picker.h"

static const CGFloat AC_ALWAYS_MIN_W = 320.0;
static const CGFloat AC_ALWAYS_OPT_H = 44.0;
static const CGFloat AC_ALWAYS_ROW_GAP = 2.0;
static const CGFloat AC_ALWAYS_ROW_R = AC_CHIP_R;
static const CGFloat AC_ALWAYS_HDR_H = 26.0;
static const CGFloat AC_ALWAYS_SEC_GAP = 6.0;
static const CGFloat AC_ALWAYS_BTN_H = AC_BTN_H;
static const CGFloat AC_ALWAYS_BTN_R = AC_CHIP_R; // concentric pill inside AC_R (22) at AC_INSET (6)
static const CGFloat AC_ALWAYS_FOOT_H = AC_H; // AC_ALWAYS_BTN_H + 2 * AC_INSET
static const CGFloat AC_ALWAYS_ICON_SZ = 20.0;

static inline CGImageRef ac_raster_app_icon(NSImage *img, CGFloat pt, CGFloat dpp) CF_RETURNS_RETAINED;
static inline CGImageRef ac_raster_app_icon(NSImage *img, CGFloat pt, CGFloat dpp) {
    if (!img || pt <= 0.0) return NULL;
    CGFloat sc = fmax(1.0, round(dpp));
    size_t px = (size_t)ceil(pt * sc);
    if (px == 0 || px > 256) return NULL;
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(NULL, px, px, 8, px * 4, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    if (!ctx) return NULL;
    CGContextSetInterpolationQuality(ctx, kCGInterpolationHigh);
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext *gc = [NSGraphicsContext graphicsContextWithCGContext:ctx flipped:NO];
    gc.imageInterpolation = NSImageInterpolationHigh;
    NSGraphicsContext.currentContext = gc;
    [img drawInRect:NSMakeRect(0.0, 0.0, (CGFloat)px, (CGFloat)px)
           fromRect:NSZeroRect
          operation:NSCompositingOperationSourceOver
           fraction:1.0];
    [NSGraphicsContext restoreGraphicsState];
    CGImageRef out = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    return out;
}

@interface HexAnnotAlwaysState : NSObject {
@public
    NSArray<HexAnnotScopeRow *> *scopes;
    NSArray<HexAnnotDestRow *> *dests;
    NSInteger selScope, selDest;
    NSInteger savedScope, savedDest;
    NSInteger alwaysState; // 1 = unsaved ("Always…"), 2 = saved ("Always ✓")
    HgTrack open;
    double wait;
    NSMutableDictionary<NSString *, id> *iconCache;
    NSRect fromHdrR, toHdrR;
    NSRect scopeR[AC_MAX_ALWAYS_SCOPES];
    NSRect destR[AC_MAX_ALWAYS_DESTS];
    NSRect leftBtnR, saveBtnR;
    CGFloat footLineY, cachedH;
}
- (void)loadFromParsed:(HexAnnotParsedSessions *)parsed;
- (void)resetForOpenWithState:(NSInteger)state;
- (BOOL)selectionChanged;
- (NSString *)leftLabel;
- (NSString *)saveLabel;
- (void)moveScope:(NSInteger)delta;
- (BOOL)stepBy:(double)dt reduced:(BOOL)reduced;
- (CGFloat)layoutForWidth:(CGFloat)w;
- (NSInteger)hitLocal:(NSPoint)lp height:(CGFloat)h;
- (BOOL)handleKeyCode:(unsigned short)code outClose:(BOOL *)outClose outCommit:(BOOL *)outCommit;
- (CGImageRef)appIconForBundle:(NSString *)bundleId label:(NSString *)label dpp:(CGFloat)dpp;
- (void)warmIcons:(CGFloat)dpp;
@end

@implementation HexAnnotAlwaysState
- (instancetype)init {
    self = [super init];
    if (self) {
        scopes = @[];
        dests = @[];
        iconCache = [NSMutableDictionary dictionary];
    }
    return self;
}
- (NSInteger)defaultScopeIndex {
    for (NSUInteger i = 0; i < scopes.count; i++) {
        if (scopes[i]->isDefault) return (NSInteger)i;
    }
    return 0;
}
- (NSInteger)defaultDestIndex {
    for (NSUInteger i = 0; i < dests.count; i++) {
        if (dests[i]->isDefault) return (NSInteger)i;
    }
    return 0;
}
- (void)loadFromParsed:(HexAnnotParsedSessions *)parsed {
    scopes = [parsed->scopes copy] ?: @[];
    dests = [parsed->dests copy] ?: @[];
    alwaysState = parsed->alwaysState;
    NSInteger sn = (NSInteger)scopes.count, dn = (NSInteger)dests.count;
    savedScope = (sn > 0 && parsed->savedScope >= 0 && parsed->savedScope < sn) ? parsed->savedScope : [self defaultScopeIndex];
    savedDest = (dn > 0 && parsed->savedDest >= 0 && parsed->savedDest < dn) ? parsed->savedDest : [self defaultDestIndex];
    if (alwaysState == 2) {
        selScope = savedScope;
        selDest = savedDest;
    } else {
        selScope = [self defaultScopeIndex];
        selDest = [self defaultDestIndex];
    }
}
- (void)resetForOpenWithState:(NSInteger)state {
    alwaysState = state;
    if (state == 2) {
        selScope = (savedScope >= 0 && savedScope < (NSInteger)scopes.count) ? savedScope : [self defaultScopeIndex];
        selDest = (savedDest >= 0 && savedDest < (NSInteger)dests.count) ? savedDest : [self defaultDestIndex];
    } else {
        selScope = [self defaultScopeIndex];
        selDest = [self defaultDestIndex];
    }
    wait = open.x == 0.0 ? AC_WAIT : 0.0; // opened again while it folds up, it turns around at once
}
- (BOOL)selectionChanged {
    return alwaysState == 2 && (selScope != savedScope || selDest != savedDest);
}
- (NSString *)leftLabel {
    return alwaysState == 2 ? @"Remove rule" : @"Cancel";
}
- (NSString *)saveLabel {
    if (alwaysState != 2) return @"Save rule";
    return [self selectionChanged] ? @"Update rule" : @"Done";
}
- (void)moveScope:(NSInteger)delta {
    NSInteger n = (NSInteger)scopes.count;
    if (n <= 0) { selScope = 0; return; }
    selScope = (selScope + delta) % n;
    if (selScope < 0) selScope += n;
}
- (BOOL)stepBy:(double)dt reduced:(BOOL)reduced {
    if (reduced) wait = 0.0;
    if (open.to > open.x && wait > 0.0) { wait -= dt; return YES; }
    return hg_step_two(&open, reduced ? AC_C_REDUCED : AC_C_IN, reduced ? AC_C_REDUCED : AC_C_OUT, dt, 0.004);
}
- (CGFloat)layoutForWidth:(CGFloat)w {
    CGFloat innerW = fmax(40.0, w - 2.0 * AC_INSET);
    CGFloat y = 3.0;
    fromHdrR = NSMakeRect(AC_INSET, y, innerW, AC_ALWAYS_HDR_H);
    y += AC_ALWAYS_HDR_H;
    NSInteger sn = MIN((NSInteger)scopes.count, AC_MAX_ALWAYS_SCOPES);
    for (NSInteger i = 0; i < sn; i++) {
        if (i > 0) y += AC_ALWAYS_ROW_GAP;
        scopeR[i] = NSMakeRect(AC_INSET, y, innerW, AC_ALWAYS_OPT_H);
        y += AC_ALWAYS_OPT_H;
    }
    NSInteger dn = MIN((NSInteger)dests.count, AC_MAX_ALWAYS_DESTS);
    if (dn > 0) {
        y += AC_ALWAYS_SEC_GAP;
        toHdrR = NSMakeRect(AC_INSET, y, innerW, AC_ALWAYS_HDR_H);
        y += AC_ALWAYS_HDR_H;
        for (NSInteger j = 0; j < dn; j++) {
            if (j > 0) y += AC_ALWAYS_ROW_GAP;
            destR[j] = NSMakeRect(AC_INSET, y, innerW, AC_ALWAYS_OPT_H);
            y += AC_ALWAYS_OPT_H;
        }
    } else {
        toHdrR = NSZeroRect;
    }
    y += AC_INSET + 2.0;
    footLineY = y;
    CGFloat by = footLineY + (AC_ALWAYS_FOOT_H - AC_ALWAYS_BTN_H) * 0.5;
    CGFloat lw = hg_text_w([self leftLabel], HG_F_BODY) + 26.0;
    CGFloat rw = hg_text_w([self saveLabel], HG_F_BODY) + 28.0;
    leftBtnR = NSMakeRect(AC_INSET, by, lw, AC_ALWAYS_BTN_H);
    saveBtnR = NSMakeRect(w - AC_INSET - rw, by, rw, AC_ALWAYS_BTN_H);
    cachedH = footLineY + AC_ALWAYS_FOOT_H;
    return cachedH;
}
- (NSInteger)hitLocal:(NSPoint)lp height:(CGFloat)h {
    CGFloat slip = h - cachedH;
    NSPoint fp = NSMakePoint(lp.x, lp.y - slip);
    if (NSPointInRect(fp, saveBtnR)) return AC_HIT_ALWAYS_SAVE;
    if (NSPointInRect(fp, leftBtnR)) return AC_HIT_ALWAYS_LEFT;
    if (lp.y >= footLineY + slip) return AC_HIT_DROP_BG;
    NSInteger sn = MIN((NSInteger)scopes.count, AC_MAX_ALWAYS_SCOPES);
    for (NSInteger i = 0; i < sn; i++) {
        if (NSPointInRect(lp, scopeR[i])) return AC_HIT_ALWAYS_SCOPE + i;
    }
    NSInteger dn = MIN((NSInteger)dests.count, AC_MAX_ALWAYS_DESTS);
    for (NSInteger j = 0; j < dn; j++) {
        if (NSPointInRect(lp, destR[j])) return AC_HIT_ALWAYS_DEST + j;
    }
    return AC_HIT_DROP_BG;
}
- (BOOL)handleKeyCode:(unsigned short)code outClose:(BOOL *)outClose outCommit:(BOOL *)outCommit {
    *outClose = NO;
    *outCommit = NO;
    if (code == 53) { *outClose = YES; return YES; }                 // Esc
    if (code == 126) { [self moveScope:-1]; return YES; }            // Up
    if (code == 125) { [self moveScope:1]; return YES; }             // Down
    if (code == 36 || code == 76) { *outCommit = YES; return YES; }  // Return / Keypad Enter
    return NO;
}
- (CGImageRef)appIconForBundle:(NSString *)bundleId label:(NSString *)label dpp:(CGFloat)dpp {
    NSString *bid = bundleId ?: @"";
    NSString *lbl = label ?: @"";
    if (bid.length == 0 && lbl.length == 0) return NULL;
    NSString *key = [NSString stringWithFormat:@"%@\t%@\t%.0f", bid, lbl.lowercaseString, fmax(1.0, round(dpp))];
    id hit = iconCache[key];
    if (hit) return hit == NSNull.null ? NULL : (__bridge CGImageRef)hit;
    NSWorkspace *ws = NSWorkspace.sharedWorkspace;
    NSImage *img = nil;
    if (bid.length > 0) {
        NSURL *url = [ws URLForApplicationWithBundleIdentifier:bid];
        if (url.path.length > 0) img = [ws iconForFile:url.path];
    }
    if (!img && lbl.length > 0) {
        for (NSRunningApplication *ra in ws.runningApplications) {
            if (!ra.bundleURL || ra.localizedName.length == 0) continue;
            if ([ra.localizedName caseInsensitiveCompare:lbl] == NSOrderedSame) {
                img = ra.icon;
                if (img) break;
            }
        }
    }
    CGImageRef cg = img ? ac_raster_app_icon(img, AC_ALWAYS_ICON_SZ, dpp) : NULL;
    if (iconCache.count > 64) [iconCache removeAllObjects];
    iconCache[key] = cg ? (__bridge_transfer id)cg : NSNull.null;
    id stored = iconCache[key];
    return stored == NSNull.null ? NULL : (__bridge CGImageRef)stored;
}
// Finding and drawing an app's icon can take longer than a frame, so it is done before the list opens on them.
- (void)warmIcons:(CGFloat)dpp {
    for (HexAnnotScopeRow *sr in scopes) if (sr->kind == AC_SK_APP) (void)[self appIconForBundle:sr->bundleId label:sr->label dpp:dpp];
}
@end

static inline void ac_draw_always_row(CGContextRef ctx, NSRect r, int glyph, CGImageRef appIcon,
                                      NSString *label, NSString *detail, BOOL on, BOOL hov, BOOL prs) {
    hg_draw_control(ctx, r, AC_ALWAYS_ROW_R, HG_QUIET, (HgTouch){ hov && !on ? 1.0 : 0.0, prs ? 1.0 : 0.0, on ? 0.82 : 0.0 }, YES);
    if (on) hg_stroke(ctx, r, AC_ALWAYS_ROW_R, 0.5, hg_white(0.09));
    CGFloat mid = NSMidY(r);
    CGFloat ix = AC_SPINE + AC_ALWAYS_ICON_SZ * 0.5;
    if (appIcon) {
        CGRect ir = CGRectMake(ac_snap(ix - AC_ALWAYS_ICON_SZ * 0.5), ac_snap(mid - AC_ALWAYS_ICON_SZ * 0.5),
                               AC_ALWAYS_ICON_SZ, AC_ALWAYS_ICON_SZ);
        CGRect plate = CGRectInset(ir, 1.75, 1.75);
        hg_fill(ctx, plate, 4.0, hg_white(0.06));
        ac_draw_image(ctx, ir, appIcon);
        hg_stroke(ctx, plate, 4.0, 0.5, hg_white(0.16));
    } else {
        NSColor *ic = hg_white(on ? 0.94 : 0.64);
        CGFloat pt = glyph == AC_G_GLOBE ? 15.0 : 14.0;
        ac_icon(ctx, glyph, ix, mid, pt, NSFontWeightMedium, ic);
    }
    CGFloat tx = AC_SPINE + AC_ALWAYS_ICON_SZ + 10.0;
    CGFloat right = NSMaxX(r) - (on ? 32.0 : 13.0);
    CGFloat maxW = fmax(24.0, right - tx);
    if (detail.length > 0) {
        hg_text(ctx, label, HG_F_BODY, tx, mid - 7.5, maxW, -1, hg_white(on ? 1.0 : 0.90));
        hg_text(ctx, detail, HG_F_SMALL, tx, mid + 8.0, maxW, -1, hg_white(on ? 0.68 : 0.54));
    } else {
        hg_text(ctx, label, HG_F_BODY, tx, mid, maxW, -1, hg_white(on ? 1.0 : 0.90));
    }
    if (on) {
        ac_icon(ctx, AC_G_CHECK, NSMaxX(r) - 18.0, mid, 11.5, NSFontWeightSemibold, hg_white(HG_INK));
    }
}

static inline void ac_draw_always_popover(CGContextRef ctx, HexAnnotAlwaysState *ap, CGFloat w, CGFloat h,
                                          NSInteger hover, NSInteger pressed) {
    CGFloat dpp = hg_dpp(ctx), hair = fmax(0.5, 1.0 / dpp);
    CGFloat slip = h - ap->cachedH, foot = ap->footLineY + slip;
    CGFloat span = fmax(20.0, w - 2.0 * AC_SPINE);

    // Subtle divider between the `Sent to …` pill row and the rule configurator.
    hg_fill(ctx, CGRectMake(0.0, ac_snap(0.0), w, hair), 0.0, hg_white(HG_HAIR));

    CGFloat ha = hg_unit(1.0 + (foot - NSMaxY(ap->fromHdrR)) / 16.0);
    if (ha > 0.004) {
        CGContextSetAlpha(ctx, ha);
        hg_text(ctx, @"When I annotate", HG_F_HEAD, AC_SPINE, NSMinY(ap->fromHdrR) + 15.0, span, -1, hg_white(0.60));
    }
    NSInteger sn = MIN((NSInteger)ap->scopes.count, AC_MAX_ALWAYS_SCOPES);
    for (NSInteger i = 0; i < sn; i++) {
        NSRect r = ap->scopeR[i];
        CGFloat a = hg_unit(1.0 + (foot - NSMaxY(r)) / 16.0);
        if (a <= 0.004) continue;
        CGContextSetAlpha(ctx, a);
        HexAnnotScopeRow *sr = ap->scopes[(NSUInteger)i];
        CGImageRef icon = sr->kind == AC_SK_APP ? [ap appIconForBundle:sr->bundleId label:sr->label dpp:dpp] : NULL;
        int glyph = ac_scope_glyph(sr->kind, sr->label);
        NSInteger hid = AC_HIT_ALWAYS_SCOPE + i;
        ac_draw_always_row(ctx, r, glyph, icon, sr->label, sr->detail, i == ap->selScope, hover == hid, pressed == hid);
    }

    NSInteger dn = MIN((NSInteger)ap->dests.count, AC_MAX_ALWAYS_DESTS);
    if (dn > 0) {
        CGFloat ta = hg_unit(1.0 + (foot - NSMaxY(ap->toHdrR)) / 16.0);
        if (ta > 0.004) {
            CGContextSetAlpha(ctx, ta);
            hg_text(ctx, @"Send to", HG_F_HEAD, AC_SPINE, NSMinY(ap->toHdrR) + 15.0, span, -1, hg_white(0.60));
        }
        for (NSInteger j = 0; j < dn; j++) {
            NSRect r = ap->destR[j];
            CGFloat a = hg_unit(1.0 + (foot - NSMaxY(r)) / 16.0);
            if (a <= 0.004) continue;
            CGContextSetAlpha(ctx, a);
            HexAnnotDestRow *dr = ap->dests[(NSUInteger)j];
            int glyph = dr->kind == AC_DK_PROJECT ? AC_G_FOLDER : AC_G_CHAT;
            NSInteger hid = AC_HIT_ALWAYS_DEST + j;
            ac_draw_always_row(ctx, r, glyph, NULL, dr->label, dr->detail, j == ap->selDest, hover == hid, pressed == hid);
        }
    }
    CGContextSetAlpha(ctx, 1.0);

    // Footer hairline + 32 pt action buttons anchored to the bottom edge.
    hg_fill(ctx, CGRectMake(0.0, ac_snap(foot), w, hair), 0.0, hg_white(HG_HAIR));
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, 0.0, slip);

    BOOL isRemove = ap->alwaysState == 2;
    HgTouch lt = { hover == AC_HIT_ALWAYS_LEFT ? 1.0 : 0.0, pressed == AC_HIT_ALWAYS_LEFT ? 1.0 : 0.0, 0.0 };
    if (isRemove && (lt.hover > 0.0 || lt.press > 0.0)) {
        hg_fill(ctx, ap->leftBtnR, AC_ALWAYS_BTN_R, hg_rgba(HG_RED, lt.press > 0.0 ? 0.24 : 0.14));
    } else {
        hg_draw_control(ctx, ap->leftBtnR, AC_ALWAYS_BTN_R, HG_QUIET, lt, YES);
    }
    NSColor *lInk = isRemove ? hg_rgba(AC_CORAL, 0.90 + 0.10 * fmax(lt.hover, lt.press))
                             : hg_control_ink(HG_QUIET, lt, YES, YES);
    hg_text(ctx, [ap leftLabel], HG_F_BODY, NSMinX(ap->leftBtnR), NSMidY(ap->leftBtnR), NSWidth(ap->leftBtnR), 0, lInk);

    HgTouch rt = { hover == AC_HIT_ALWAYS_SAVE ? 1.0 : 0.0, pressed == AC_HIT_ALWAYS_SAVE ? 1.0 : 0.0, 0.0 };
    hg_draw_control(ctx, ap->saveBtnR, AC_ALWAYS_BTN_R, HG_SOLID, rt, YES);
    NSColor *rInk = hg_control_ink(HG_SOLID, rt, NO, YES);
    hg_text(ctx, [ap saveLabel], HG_F_BODY, NSMinX(ap->saveBtnR), NSMidY(ap->saveBtnR), NSWidth(ap->saveBtnR), 0, rInk);

    CGContextRestoreGState(ctx);
}

#endif
