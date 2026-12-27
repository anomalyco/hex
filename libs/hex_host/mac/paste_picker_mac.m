#import "hex_host.h"
#import "paste_picker_glass.h"
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <AVFoundation/AVFoundation.h>
#import <objc/runtime.h>
#include <unistd.h>
#include <pthread.h>
#include <dispatch/dispatch.h>
#include <math.h>
#include <string.h>

// Every radius is its parent's radius minus the inset between them, so corners stay concentric.
enum { PP_MAX_ROWS = 128 };
static const CGFloat PP_W = 700, PP_H = 514, PP_RAD = 22, PP_IN = 6, PP_SH = 48, PP_FH = 32, PP_BH = 434;
static const CGFloat PP_RW = 300, PP_RPX = 10, PP_RH = 72, PP_RGAP = 2, PP_LH = 18, PP_DH = 28, PP_FADE = 8;
static const CGFloat PP_DIG = 18, PP_TW = 44, PP_TH = 32, PP_PAD = 16, PP_BIN = 8, PP_PMAX = 220, PP_AH = 28;
static const CGFloat PP_CH = 26, PP_CHIN = 5, PP_SEGIN = 2, PP_TX = 44;
#define PP_R1 (PP_RAD - PP_IN)       // search field, rows, preview pane
#define PP_RCHIP (PP_R1 - PP_CHIN)   // filter pills in the search field
#define PP_RKEY (PP_R1 - PP_RPX)     // digit in a row
#define PP_R2 (PP_R1 - PP_BIN)       // thumbnail, badge, media and buttons
#define PP_RSEG (PP_R2 - PP_SEGIN)   // Cleaned / Raw halves
typedef NS_ENUM(NSInteger, PPScope) { PPScopeAll, PPScopeDict, PPScopeShot, PPScopeVid, PPScopeAnnot };
typedef NS_ENUM(NSInteger, PPBtnKind) { PPBtnN, PPBtnPri, PPBtnGhost, PPBtnSeg };
typedef NS_ENUM(NSInteger, PPCol) {
    PPCBg, PPCField, PPCPane, PPCWell, PPCSel, PPCHov, PPCPress, PPCHair, PPCText, PPCMuted, PPCFaint, PPCAccent, PPCOk,
    PPCBtnBg, PPCBtnH, PPCBtnC, PPCBtnCFg, PPCSeg, PPCInfoBg, PPCInfoFg, PPCWarnBg, PPCWarnFg, PPColN,
};
typedef struct { BOOL isDay; NSUInteger idx; CGFloat y, h; } PPSlot;
typedef struct { uint32_t hex; float a; } PPRgba;
// ---- Thread-safe ABI state ----
static pthread_mutex_t g_lock = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_gen = 0, g_open = 0, g_act = 0, g_act_idx = 0, g_seq = 0, g_cseq = 0;
static uint64_t pp_gen(void) { pthread_mutex_lock(&g_lock); uint64_t v = g_gen; pthread_mutex_unlock(&g_lock); return v; }
static uint64_t pp_seq(void) { pthread_mutex_lock(&g_lock); uint64_t v = g_seq; pthread_mutex_unlock(&g_lock); return v; }
static bool pp_seq_cur(uint64_t s) { pthread_mutex_lock(&g_lock); bool ok = (s == g_seq && s > g_cseq); pthread_mutex_unlock(&g_lock); return ok; }
static void pp_drop(uint64_t gen) {
    BOOL w = NO; pthread_mutex_lock(&g_lock); if (g_gen == gen && g_open) { g_open = 0; w = YES; } pthread_mutex_unlock(&g_lock);
    if (w) hex_mac_wake_ui(); }
// ---- Theme tokens (always dark, like the HUD glass) & drawing helpers ----
static NSColor *pp_col(PPCol idx) {
    static NSColor *cache[PPColN]; static dispatch_once_t once;
    dispatch_once(&once, ^{
        static const PPRgba sp[PPColN] = {
            [PPCBg] = {0x19191C,1}, [PPCField] = {0xF2F7FF,0.08f}, [PPCPane] = {0xF2F7FF,0.055f}, [PPCWell] = {0xF2F7FF,0.06f},
            [PPCSel] = {0xF2F7FF,0.14f}, [PPCHov] = {0xF2F7FF,0.07f}, [PPCPress] = {0xF2F7FF,0.18f}, [PPCHair] = {0xF2F7FF,0.10f},
            [PPCText] = {0xFAFAFA,1}, [PPCMuted] = {0xC8CAD2,1}, [PPCFaint] = {0xABAEB8,1}, [PPCAccent] = {0x6E8BFF,1}, [PPCOk] = {0x4ADE80,1},
            [PPCBtnBg] = {0xF2F7FF,0.10f}, [PPCBtnH] = {0xF2F7FF,0.16f}, [PPCBtnC] = {0xF2F2F2,1}, [PPCBtnCFg] = {0x161616,1}, [PPCSeg] = {0xF2F7FF,0.16f},
            [PPCInfoBg] = {0x5B7CFF,0.24f}, [PPCInfoFg] = {0xB4C3FF,1}, [PPCWarnBg] = {0xF2B93C,0.20f}, [PPCWarnFg] = {0xF7D88C,1},
        };
        for (int i = 0; i < PPColN; i++) cache[i] = hg_rgba(sp[i].hex, (CGFloat)sp[i].a);
    });
    return cache[idx];
}
static inline NSFont *pp_fn(CGFloat s, NSFontWeight w) { return [NSFont systemFontOfSize:s weight:w]; }
static inline NSFont *pp_mf(CGFloat s, NSFontWeight w) { return [NSFont monospacedDigitSystemFontOfSize:s weight:w]; }
static void pp_draw_sym(NSString *name, CGFloat pt, NSFontWeight w, NSColor *c, NSRect box) { hg_draw_symbol(NSGraphicsContext.currentContext.CGContext, name, pt, w, NSMidX(box), NSMidY(box), c); }
static void pp_clip(NSRect r, CGFloat rad) { hg_clip(NSGraphicsContext.currentContext.CGContext, r, rad); }
static void pp_fade_x(NSRect r) {
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    CGContextSaveGState(ctx); CGContextSetBlendMode(ctx, kCGBlendModeDestinationOut);
    static NSGradient *g; static dispatch_once_t o;
    dispatch_once(&o, ^{ g = [[NSGradient alloc] initWithStartingColor:[NSColor colorWithWhite:0 alpha:0] endingColor:[NSColor colorWithWhite:0 alpha:1]]; });
    [g drawInRect:r angle:0]; CGContextRestoreGState(ctx); }
static void pp_line(NSString *s, NSRect r, NSFont *f, NSColor *c, CGFloat fw) {
    if (!s.length || NSWidth(r) <= 1) return;
    NSDictionary *a = @{NSFontAttributeName: f, NSForegroundColorAttributeName: c};
    NSSize z = [s sizeWithAttributes:a]; NSPoint pt = NSMakePoint(NSMinX(r), round(NSMidY(r) - z.height * 0.5));
    if (z.width <= NSWidth(r) + 0.5 || fw <= 0) { [s drawAtPoint:pt withAttributes:a]; return; }
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    CGContextSaveGState(ctx); CGContextClipToRect(ctx, r); CGContextBeginTransparencyLayerWithRect(ctx, r, NULL);
    [s drawAtPoint:pt withAttributes:a];
    CGFloat w = MIN(fw, NSWidth(r) * 0.35); pp_fade_x(NSMakeRect(NSMaxX(r) - w, NSMinY(r), w, NSHeight(r)));
    CGContextEndTransparencyLayer(ctx); CGContextRestoreGState(ctx); }
static void pp_center(NSString *s, NSRect r, NSFont *f, NSColor *c) {
    NSDictionary *a = @{NSFontAttributeName: f, NSForegroundColorAttributeName: c}; NSSize z = [s sizeWithAttributes:a];
    [s drawAtPoint:NSMakePoint(round(NSMidX(r) - z.width * 0.5), round(NSMidY(r) - z.height * 0.5)) withAttributes:a]; }
static NSMutableArray<NSString *> *pp_tokens(NSString *s) {
    NSMutableArray<NSString *> *o = [NSMutableArray array];
    for (NSString *p in [s componentsSeparatedByCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]]) if (p.length) [o addObject:p];
    return o; }
static NSString *pp_kind(uint64_t k) { static NSString *const n[4] = {@"Dictation",@"Screenshot",@"Video",@"Annotation"}; return n[k <= 3 ? k : 0]; }
static NSString *pp_scope(PPScope s) { static NSString *const n[5] = {@"All",@"Dictations",@"Shots",@"Videos",@"Annotations"}; return n[(s >= 0 && s <= 4) ? s : 0]; }
static NSString *pp_infer_day(NSString *sub) {
    NSString *l = sub.lowercaseString; if (!l.length) return @"";
    if ([l isEqualToString:@"just now"] || [l hasSuffix:@"s ago"] || [l hasSuffix:@"m ago"] || [l hasSuffix:@"h ago"] || [l isEqualToString:@"today"]) return @"Today";
    if ([l isEqualToString:@"1d ago"] || [l isEqualToString:@"yesterday"]) return @"Yesterday";
    return ([l hasSuffix:@"d ago"] || [l hasSuffix:@"w ago"]) ? @"Earlier" : @"";
}
static NSString *pp_local_day(int64_t ms) {
    NSDate *d = [NSDate dateWithTimeIntervalSince1970:(NSTimeInterval)ms / 1000.0]; NSCalendar *c = [NSCalendar currentCalendar];
    return [c isDateInToday:d] ? @"Today" : ([c isDateInYesterday:d] ? @"Yesterday" : @"Earlier"); }
static NSTrackingArea *pp_track(NSView *v, NSTrackingArea *old, NSTrackingAreaOptions o) {
    if (old) [v removeTrackingArea:old];
    NSTrackingArea *t = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:o owner:v userInfo:nil]; [v addTrackingArea:t]; return t;
}
// ---- Model, Panel, Shift-wheel ScrollView, Pill Button ----
@interface HexPPRow : NSObject
@property (nonatomic) NSUInteger origIdx; @property (nonatomic) uint64_t kind; @property (nonatomic) BOOL hasRaw, triedImg, askedVid;
@property (nonatomic, copy) NSString *rowId, *title, *dispTitle, *subtitle, *previewPath, *fullText, *dayLabel, *rawText, *appName, *stats, *mediaMeta, *haystack;
@property (nonatomic, strong) NSImage *img;
@end
@implementation HexPPRow @end
static NSImage *pp_load_img(HexPPRow *r) {
    if (!r || !r.kind || r.img || r.triedImg) return r ? r.img : nil;
    r.triedImg = YES; if (!r.previewPath.length || r.kind == 2) return nil;
    NSImage *i = [[NSImage alloc] initWithContentsOfFile:r.previewPath];
    if (!i || !i.isValid || i.size.width <= 0 || i.size.height <= 0) return nil;
    r.img = i; NSImageRep *rep = i.representations.firstObject;
    NSInteger pw = rep ? rep.pixelsWide : (NSInteger)round(i.size.width), ph = rep ? rep.pixelsHigh : (NSInteger)round(i.size.height);
    if (pw > 0 && ph > 0 && !r.mediaMeta.length) r.mediaMeta = [NSString stringWithFormat:@"%ld×%ld", (long)pw, (long)ph];
    return i; }
@interface HexPPPanel : NSPanel @end
@implementation HexPPPanel - (BOOL)canBecomeKeyWindow { return YES; } - (BOOL)canBecomeMainWindow { return NO; } @end
@interface HexPPScroll : NSScrollView @end
@implementation HexPPScroll
- (void)scrollWheel:(NSEvent *)e {
    if ((e.modifierFlags & NSEventModifierFlagShift) && e.scrollingDeltaY == 0 && e.scrollingDeltaX != 0 && self.documentView) {
        CGFloat dy = e.hasPreciseScrollingDeltas ? e.scrollingDeltaX : e.scrollingDeltaX * 2.5;
        NSClipView *cv = self.contentView; CGFloat mx = MAX(0, NSHeight(self.documentView.frame) - NSHeight(cv.bounds));
        [cv scrollToPoint:NSMakePoint(cv.bounds.origin.x, MAX(0, MIN(mx, self.documentView.isFlipped ? cv.bounds.origin.y - dy : cv.bounds.origin.y + dy)))];
        [self reflectScrolledClipView:cv]; return;
    }
    [super scrollWheel:e]; } @end
@interface HexPPBtn : NSButton
@property (nonatomic) PPBtnKind kind; @property (nonatomic) CGFloat rad, fsize, px; @property (nonatomic) BOOL hov;
@property (nonatomic, copy) NSString *hint; @property (nonatomic, strong) NSColor *fgOverride;
- (CGFloat)fitW;
@end
@implementation HexPPBtn { NSTrackingArea *_ta; }
- (instancetype)initWithFrame:(NSRect)f { if ((self = [super initWithFrame:f])) { _rad = PP_R2; _fsize = 12; _px = 10; self.bordered = NO; self.focusRingType = NSFocusRingTypeNone; [self setButtonType:NSButtonTypeMomentaryChange]; } return self; }
- (BOOL)isFlipped { return YES; } - (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }
- (void)updateTrackingAreas { [super updateTrackingAreas]; _ta = pp_track(self, _ta, NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect); }
- (void)mouseEntered:(NSEvent *)e { (void)e; _hov = YES; [self setNeedsDisplay:YES]; } - (void)mouseExited:(NSEvent *)e { (void)e; _hov = NO; [self setNeedsDisplay:YES]; }
- (NSFont *)tfont { return pp_fn(_fsize, NSFontWeightMedium); }
- (CGFloat)fitW {
    CGFloat w = ceil([self.title sizeWithAttributes:@{NSFontAttributeName: self.tfont}].width) + _px * 2;
    return _hint.length ? w + 6 + ceil([_hint sizeWithAttributes:@{NSFontAttributeName: pp_fn(_fsize - 0.5, NSFontWeightRegular)}].width) : w;
}
- (void)drawRect:(NSRect)d {
    (void)d; BOOL dn = ((NSButtonCell *)self.cell).highlighted; NSRect b = self.bounds;
    NSColor *fill = nil, *fg = pp_col(PPCText);
    if (_kind == PPBtnPri) { fill = [pp_col(PPCBtnC) colorWithAlphaComponent:(dn ? 0.78 : (_hov ? 0.90 : 1))]; fg = pp_col(PPCBtnCFg); }
    else if (_kind == PPBtnN) { fill = pp_col(dn ? PPCPress : (_hov ? PPCBtnH : PPCBtnBg)); fg = _fgOverride ?: fg; }
    else if (_kind == PPBtnSeg) fill = pp_col(PPCSeg);
    else { if (dn || _hov) fill = pp_col(dn ? PPCPress : PPCHov); fg = _fgOverride ?: pp_col(_hov ? PPCText : PPCMuted); }
    if (!self.enabled) fg = [fg colorWithAlphaComponent:0.4];
    if (fill) pp_fill(b, _rad, fill);
    if (!_hint.length) { pp_center(self.title, b, self.tfont, fg); return; }
    NSDictionary *ta = @{NSFontAttributeName: self.tfont, NSForegroundColorAttributeName: fg};
    NSDictionary *ka = @{NSFontAttributeName: pp_fn(_fsize - 0.5, NSFontWeightRegular), NSForegroundColorAttributeName: [fg colorWithAlphaComponent:_kind == PPBtnPri ? 0.60 : 0.55]};
    NSSize tz = [self.title sizeWithAttributes:ta], kz = [_hint sizeWithAttributes:ka]; CGFloat x = round(NSMidX(b) - (tz.width + 6 + kz.width) * 0.5);
    [self.title drawAtPoint:NSMakePoint(x, round(NSMidY(b) - tz.height * 0.5)) withAttributes:ta];
    CGFloat base = round(NSMidY(b) - tz.height * 0.5) + self.tfont.ascender; // Share the title's baseline.
    [_hint drawAtPoint:NSMakePoint(x + tz.width + 6, base - ((NSFont *)ka[NSFontAttributeName]).ascender) withAttributes:ka]; } @end
static HexPPBtn *pp_btn(NSString *t, NSString *h, PPBtnKind k, id tgt, SEL act) {
    HexPPBtn *b = [[HexPPBtn alloc] initWithFrame:NSZeroRect]; b.title = t; b.hint = h; b.kind = k; b.target = tgt; b.action = act; return b; }
// ---- Pinned day header (rows fade out beneath it, see pp_edge_fade) ----
@interface HexPPSticky : NSView
@property (nonatomic, copy) NSString *label; @property (nonatomic) CGFloat push; @property (nonatomic, weak) NSScrollView *wheelTarget;
@end
@implementation HexPPSticky
- (BOOL)isFlipped { return YES; } - (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }
- (void)mouseDown:(NSEvent *)e { (void)e; } // Block click-through on pinned day header (#3915).
- (void)scrollWheel:(NSEvent *)e { if (_wheelTarget) [_wheelTarget scrollWheel:e]; }
- (NSView *)hitTest:(NSPoint)pt {
    if (self.hidden || !_label.length) return nil;
    NSPoint p = [self convertPoint:pt fromView:self.superview];
    return (p.x >= 0 && p.x <= NSWidth(self.bounds) && p.y >= 0 && p.y < MAX(0, PP_DH + _push)) ? self : nil; }
- (void)drawRect:(NSRect)d {
    (void)d; CGFloat w = NSWidth(self.bounds);
    [NSGraphicsContext saveGraphicsState]; NSRectClip(NSMakeRect(0, 0, w, MAX(0, PP_DH + _push)));
    pp_line(_label, NSMakeRect(PP_PAD, _push, w - PP_PAD * 2, PP_DH), pp_fn(11, NSFontWeightSemibold), pp_col(PPCFaint), 16);
    [NSGraphicsContext restoreGraphicsState];
}
@end
// ---- Left rail list ----
@interface HexPPRail : NSView
@property (nonatomic) NSUInteger selIdx; @property (nonatomic) NSInteger pinnedDay; @property (nonatomic) BOOL showDigits;
@property (nonatomic, readonly) BOOL hasDays; @property (nonatomic, copy) void (^onPick)(NSUInteger idx, BOOL act);
- (void)setRows:(NSArray<HexPPRow *> *)rows; - (NSRect)rectForRow:(NSUInteger)fi;
- (void)stickyAt:(CGFloat)sy label:(NSString * __autoreleasing *)ol day:(NSInteger *)od push:(CGFloat *)op fade:(CGFloat *)of;
@end
@implementation HexPPRail { NSArray<HexPPRow *> *_rows; NSArray<NSString *> *_days; NSData *_slots; NSUInteger _n; NSInteger _hov; NSTrackingArea *_ta; }
- (instancetype)initWithFrame:(NSRect)f { if ((self = [super initWithFrame:f])) { _hov = _pinnedDay = -1; _showDigits = YES; } return self; }
- (BOOL)isFlipped { return YES; } - (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; } - (BOOL)hasDays { return _days.count > 0; }
- (void)updateTrackingAreas { [super updateTrackingAreas]; _ta = pp_track(self, _ta, NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited | NSTrackingActiveInKeyWindow | NSTrackingInVisibleRect); }
- (void)setRows:(NSArray<HexPPRow *> *)rows {
    _rows = [rows copy] ?: @[]; NSMutableArray<NSString *> *days = [NSMutableArray array];
    NSMutableData *buf = [NSMutableData dataWithCapacity:(_rows.count + 4) * sizeof(PPSlot)];
    NSString *last = nil; CGFloat y = 0;
    for (NSUInteger i = 0; i < _rows.count; i++) {
        NSString *dl = _rows[i].dayLabel;
        if (dl.length && ![dl isEqualToString:last]) { PPSlot ds = {YES, days.count, y, PP_DH}; [buf appendBytes:&ds length:sizeof(ds)]; [days addObject:dl]; last = dl; y += PP_DH; }
        PPSlot rs = {NO, i, y, PP_RH}; [buf appendBytes:&rs length:sizeof(rs)]; y += PP_RH + PP_RGAP;
    }
    _days = [days copy]; _slots = [buf copy]; _n = _slots.length / sizeof(PPSlot); _hov = -1;
    CGFloat minH = self.enclosingScrollView ? NSHeight(self.enclosingScrollView.contentView.bounds) : PP_BH;
    [self setFrameSize:NSMakeSize(PP_RW, MAX(y + PP_FADE, minH))]; [self setNeedsDisplay:YES];
}
- (NSRect)rectForRow:(NSUInteger)fi {
    const PPSlot *s = _slots.bytes;
    for (NSUInteger i = 0; i < _n; i++) if (!s[i].isDay && s[i].idx == fi) return NSMakeRect(PP_IN, s[i].y, PP_RW - PP_IN * 2, s[i].h);
    return NSZeroRect; }
- (void)setSelIdx:(NSUInteger)i { [self setNeedsDisplayInRect:[self rectForRow:_selIdx]]; _selIdx = i; [self setNeedsDisplayInRect:[self rectForRow:i]]; }
- (void)stickyAt:(CGFloat)sy label:(NSString * __autoreleasing *)ol day:(NSInteger *)od push:(CGFloat *)op fade:(CGFloat *)of {
    *ol = nil; *od = -1; *op = *of = 0;
    const PPSlot *s = _slots.bytes; NSInteger cur = -1, nxt = -1;
    for (NSUInteger i = 0; i < _n; i++) { if (!s[i].isDay) continue; if (s[i].y <= sy + 0.5) cur = (NSInteger)i; else { nxt = (NSInteger)i; break; } }
    if (cur < 0) return;
    PPSlot cs = s[cur]; *ol = _days[cs.idx]; *od = (NSInteger)cs.idx; *of = MIN(PP_FADE, MAX(0, sy - cs.y));
    if (nxt >= 0) *op = MIN(0, s[nxt].y - sy - PP_DH); }
- (NSInteger)rowAt:(NSPoint)p {
    if (p.x < PP_IN || p.x > PP_RW - PP_IN) return -1;
    const PPSlot *s = _slots.bytes;
    for (NSUInteger i = 0; i < _n; i++) if (p.y >= s[i].y && p.y < s[i].y + s[i].h) return s[i].isDay ? -1 : (NSInteger)s[i].idx;
    return -1; }
- (void)mouseMoved:(NSEvent *)e { NSInteger i = [self rowAt:[self convertPoint:e.locationInWindow fromView:nil]]; if (i != _hov) { _hov = i; [self setNeedsDisplay:YES]; } }
- (void)mouseExited:(NSEvent *)e { (void)e; if (_hov != -1) { _hov = -1; [self setNeedsDisplay:YES]; } }
- (void)mouseDown:(NSEvent *)e { NSInteger i = [self rowAt:[self convertPoint:e.locationInWindow fromView:nil]]; if (i >= 0 && _onPick) _onPick((NSUInteger)i, e.clickCount >= 2); }
- (void)drawRect:(NSRect)dirty {
    const PPSlot *s = _slots.bytes;
    NSFont *df = pp_fn(11, NSFontWeightSemibold), *mf = pp_mf(11, NSFontWeightRegular), *kf = pp_mf(11, NSFontWeightMedium);
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init]; ps.minimumLineHeight = ps.maximumLineHeight = PP_LH; ps.lineBreakMode = NSLineBreakByWordWrapping;
    NSDictionary *ta = @{NSFontAttributeName: pp_fn(13, NSFontWeightRegular), NSForegroundColorAttributeName: pp_col(PPCText), NSParagraphStyleAttributeName: ps};
    NSStringDrawingOptions opts = NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingUsesFontLeading;
    for (NSUInteger i = 0; i < _n; i++) {
        PPSlot sl = s[i]; if (sl.y + sl.h < NSMinY(dirty) - 2 || sl.y > NSMaxY(dirty) + 2) continue;
        if (sl.isDay) { if ((NSInteger)sl.idx != _pinnedDay) pp_line(_days[sl.idx], NSMakeRect(PP_PAD, sl.y, PP_RW - PP_PAD * 2, sl.h), df, pp_col(PPCFaint), 16); continue; }
        NSUInteger fi = sl.idx; HexPPRow *r = _rows[fi]; BOOL sel = (fi == _selIdx), hov = (!sel && (NSInteger)fi == _hov), thumb = (r.kind != 0);
        NSRect rr = NSMakeRect(PP_IN, sl.y, PP_RW - PP_IN * 2, sl.h);
        if (sel || hov) pp_fill(rr, PP_R1, pp_col(sel ? PPCSel : PPCHov));
        CGFloat tx = PP_TX, tw = NSMaxX(rr) - (thumb ? PP_BIN + PP_TW + 10 : PP_RPX) - tx;
        NSAttributedString *as = [[NSAttributedString alloc] initWithString:r.dispTitle attributes:ta];
        CGFloat mh = [as boundingRectWithSize:NSMakeSize(tw, 200) options:opts].size.height;
        BOOL one = (mh <= PP_LH + 3);
        CGFloat th = one ? PP_LH : PP_LH * 2, ty = one ? round(NSMinY(rr) + (PP_RH - PP_LH - 17) * 0.5) : NSMinY(rr) + 9;
        if (_showDigits && fi < 9) {
            NSRect kr = NSMakeRect(NSMinX(rr) + PP_RPX, ty, PP_DIG, PP_DIG);
            if (sel) pp_fill(kr, PP_RKEY, pp_col(PPCHair));
            pp_center([NSString stringWithFormat:@"%lu", (unsigned long)(fi + 1)], kr, kf, pp_col(sel ? PPCText : PPCFaint));
        }
        if (thumb) {
            NSRect tr = NSMakeRect(NSMaxX(rr) - PP_BIN - PP_TW, round(NSMidY(rr) - PP_TH * 0.5), PP_TW, PP_TH);
            pp_fill(tr, PP_R2, pp_col(PPCWell)); NSImage *im = pp_load_img(r);
            if (im) {
                [NSGraphicsContext saveGraphicsState]; pp_clip(tr, PP_R2);
                CGFloat sc = MAX(NSWidth(tr) / im.size.width, NSHeight(tr) / im.size.height); NSSize fs = NSMakeSize(im.size.width * sc, im.size.height * sc);
                [im drawInRect:NSMakeRect(NSMidX(tr) - fs.width * 0.5, NSMidY(tr) - fs.height * 0.5, fs.width, fs.height) fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1 respectFlipped:YES hints:nil];
                [NSGraphicsContext restoreGraphicsState];
            } else pp_draw_sym(r.kind == 2 ? @"film" : @"photo", 12, NSFontWeightRegular, pp_col(PPCFaint), tr);
        }
        NSRect trect = NSMakeRect(tx, ty, tw, th);
        [as drawWithRect:trect options:opts | NSStringDrawingTruncatesLastVisibleLine];
        NSString *lead = r.appName.length ? r.appName : (r.kind ? pp_kind(r.kind) : @"");
        NSString *meta = (lead.length && r.subtitle.length) ? [NSString stringWithFormat:@"%@ · %@", lead, r.subtitle] : (lead.length ? lead : (r.subtitle.length ? r.subtitle : pp_kind(r.kind)));
        pp_line(meta, NSMakeRect(tx, ty + th + 2, tw, 15), mf, pp_col(sel ? PPCMuted : PPCFaint), 16);
    }
}
@end
// ---- Right split inspector ----
@interface HexPPInspector : NSView
@property (nonatomic) BOOL showRaw, copied; @property (nonatomic, copy) void (^onAct)(NSInteger code);
- (void)showRow:(HexPPRow *)r; - (void)refresh;
@end
@implementation HexPPInspector { HexPPRow *_r; HexPPScroll *_sv; NSTextView *_tv; HexPPBtn *_bCln, *_bRaw, *_bOpen, *_bCopy, *_bPaste; NSRect _picR, _segR; }
- (instancetype)initWithFrame:(NSRect)f {
    if (!(self = [super initWithFrame:f])) return nil;
    CGFloat iw = NSWidth(f) - PP_PAD * 2;
    _sv = [[HexPPScroll alloc] initWithFrame:NSMakeRect(PP_PAD, 48, iw, 280)]; _sv.wantsLayer = YES;
    _sv.drawsBackground = NO; _sv.hasVerticalScroller = _sv.autohidesScrollers = YES; _sv.borderType = NSNoBorder; _sv.scrollerStyle = NSScrollerStyleOverlay;
    _tv = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, iw, 280)];
    _tv.editable = _tv.selectable = _tv.drawsBackground = _tv.horizontallyResizable = NO; _tv.verticallyResizable = YES;
    _tv.backgroundColor = [NSColor clearColor]; _tv.autoresizingMask = NSViewWidthSizable;
    _tv.textContainer.containerSize = NSMakeSize(iw, CGFLOAT_MAX); _tv.textContainer.widthTracksTextView = YES;
    _tv.textContainer.lineFragmentPadding = 0; _tv.textContainerInset = NSMakeSize(0, PP_FADE); _sv.documentView = _tv;
    _bCln = pp_btn(@"Cleaned", nil, PPBtnSeg, self, @selector(tap:)); _bCln.tag = 10; _bCln.rad = PP_RSEG; _bCln.fsize = 11.5;
    _bRaw = pp_btn(@"Raw", nil, PPBtnGhost, self, @selector(tap:)); _bRaw.tag = 11; _bRaw.rad = PP_RSEG; _bRaw.fsize = 11.5;
    _bOpen = pp_btn(@"Open", nil, PPBtnN, self, @selector(tap:)); _bOpen.tag = 3;
    _bCopy = pp_btn(@"Copy", @"⌘C", PPBtnN, self, @selector(tap:)); _bCopy.tag = 2;
    _bPaste = pp_btn(@"Paste", @"↵", PPBtnPri, self, @selector(tap:)); _bPaste.tag = 1;
    for (NSView *v in @[_sv, _bCln, _bRaw, _bOpen, _bCopy, _bPaste]) [self addSubview:v];
    [self layoutBtns]; return self; }
- (BOOL)isFlipped { return YES; } - (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; } - (void)tap:(NSButton *)b { if (_onAct) _onAct(b.tag); }
- (void)mouseDown:(NSEvent *)e { if (_r && _r.kind && NSPointInRect([self convertPoint:e.locationInWindow fromView:nil], _picR) && _onAct) { _onAct(3); return; } [super mouseDown:e]; }
- (NSString *)shownText { return !_r ? @"" : ((_showRaw && _r.hasRaw) ? (_r.rawText ?: @"") : (_r.fullText.length ? _r.fullText : (_r.title ?: @""))); }
- (NSString *)whenStr { return !_r ? @"" : ((_r.dayLabel.length && _r.subtitle.length) ? [NSString stringWithFormat:@"%@ · %@", _r.dayLabel, _r.subtitle] : (_r.subtitle.length ? _r.subtitle : (_r.dayLabel ?: @""))); }
- (NSString *)statsStr {
    if (!_r) return @"";
    NSMutableArray<NSString *> *p = [NSMutableArray array]; NSUInteger wc = pp_tokens(_r.kind ? _r.fullText : self.shownText).count;
    if (wc) [p addObject:wc == 1 ? @"1 word" : [NSString stringWithFormat:@"%lu words", (unsigned long)wc]];
    if (_r.mediaMeta.length) [p addObject:_r.mediaMeta];
    if (_r.stats.length) [p addObject:_r.stats];
    return [p componentsJoinedByString:@" · "]; }
- (void)loadVid:(HexPPRow *)r {
    if (!r || r.kind != 2 || r.img || r.askedVid || !r.previewPath.length) return;
    r.askedVid = YES;
    AVAssetImageGenerator *gen = [[AVAssetImageGenerator alloc] initWithAsset:[AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:r.previewPath] options:nil]];
    gen.appliesPreferredTrackTransform = YES; gen.maximumSize = NSMakeSize(1200, 1200);
    __weak HexPPInspector *ws = self; __weak HexPPRow *wr = r;
    [gen generateCGImageAsynchronouslyForTime:CMTimeMake(1, 30) completionHandler:^(CGImageRef cg, CMTime at, NSError *err) {
        (void)at; (void)err; (void)gen; if (!cg) return;
        CGImageRetain(cg); size_t pw = CGImageGetWidth(cg), ph = CGImageGetHeight(cg);
        dispatch_async(dispatch_get_main_queue(), ^{
            HexPPInspector *ss = ws; HexPPRow *sr = wr; if (!sr) { CGImageRelease(cg); return; }
            sr.img = [[NSImage alloc] initWithCGImage:cg size:NSMakeSize((CGFloat)pw, (CGFloat)ph)]; CGImageRelease(cg);
            if (pw && ph && !sr.mediaMeta.length) sr.mediaMeta = [NSString stringWithFormat:@"%zu×%zu", pw, ph];
            if (ss && ss->_r == sr) { [ss setNeedsDisplay:YES]; if (ss.onAct) ss.onAct(12); }
        });
    }]; }
- (void)updateText {
    if (!_r || _r.kind) { [_tv.textStorage setAttributedString:[[NSAttributedString alloc] initWithString:@""]]; return; }
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init]; ps.minimumLineHeight = ps.maximumLineHeight = 21;
    [_tv.textStorage setAttributedString:[[NSAttributedString alloc] initWithString:self.shownText attributes:@{NSFontAttributeName: pp_fn(14, NSFontWeightRegular), NSForegroundColorAttributeName: pp_col(PPCText), NSParagraphStyleAttributeName: ps}]];
}
- (void)layoutBtns {
    CGFloat rx = NSWidth(self.bounds) - PP_BIN, ay = NSHeight(self.bounds) - PP_BIN - PP_AH;
    BOOL has = (_r != nil), seg = (has && _r.hasRaw);
    _bCln.hidden = _bRaw.hidden = !seg; _bCln.kind = _showRaw ? PPBtnGhost : PPBtnSeg; _bRaw.kind = _showRaw ? PPBtnSeg : PPBtnGhost;
    CGFloat w0 = _bCln.fitW, w1 = _bRaw.fitW; _segR = seg ? NSMakeRect(PP_BIN, ay, w0 + w1 + PP_SEGIN * 3, PP_AH) : NSZeroRect;
    _bCln.frame = NSMakeRect(PP_BIN + PP_SEGIN, ay + PP_SEGIN, w0, PP_AH - PP_SEGIN * 2); _bRaw.frame = NSMakeRect(NSMaxX(_bCln.frame) + PP_SEGIN, ay + PP_SEGIN, w1, PP_AH - PP_SEGIN * 2);
    _bPaste.hidden = _bCopy.hidden = !has; _bOpen.hidden = !(has && _r.kind);
    for (HexPPBtn *b in @[_bPaste, _bCopy, _bOpen]) { CGFloat bw = b.fitW; b.frame = NSMakeRect(rx - bw, ay, bw, PP_AH); rx -= bw + 6; }
}
- (void)refresh {
    _bCopy.title = _copied ? @"Copied" : @"Copy"; _bCopy.hint = _copied ? @"" : @"⌘C"; _bCopy.fgOverride = _copied ? pp_col(PPCOk) : nil;
    [self updateText]; [self layoutBtns]; [self setNeedsDisplay:YES];
    for (HexPPBtn *b in @[_bCln, _bRaw, _bOpen, _bCopy, _bPaste]) [b setNeedsDisplay:YES]; }
- (void)showRow:(HexPPRow *)r {
    BOOL ch = (_r != r); _r = r; BOOL txt = (r && !r.kind); _sv.hidden = !txt;
    if (r && !txt) { (void)pp_load_img(r); [self loadVid:r]; }
    CGFloat w = NSWidth(self.bounds), top = 48, bh = NSHeight(self.bounds) - top - PP_BIN * 2 - PP_AH;
    _sv.frame = NSMakeRect(PP_PAD, top, w - PP_PAD * 2, bh); pp_edge_fade(_sv, 0, PP_FADE, PP_FADE);
    _picR = NSMakeRect(PP_BIN, top + PP_BIN, w - PP_BIN * 2, PP_PMAX);
    [self updateText]; if (ch && txt) { [_sv.contentView scrollToPoint:NSZeroPoint]; [_sv reflectScrolledClipView:_sv.contentView]; }
    [self layoutBtns]; [self setNeedsDisplay:YES]; }
- (void)drawRect:(NSRect)d {
    (void)d; pp_fill(self.bounds, PP_R1, pp_col(PPCPane)); if (!_r) return;
    CGFloat w = NSWidth(self.bounds); NSString *tag = pp_kind(_r.kind); NSFont *tf = pp_fn(11, NSFontWeightMedium);
    CGFloat tw = ceil([tag sizeWithAttributes:@{NSFontAttributeName: tf}].width) + 16; NSRect tr = NSMakeRect(w - PP_BIN - tw, PP_BIN, tw, 22);
    BOOL info = (_r.kind == 1 || _r.kind == 3), warn = (_r.kind == 2);
    pp_fill(tr, PP_R2, pp_col(info ? PPCInfoBg : (warn ? PPCWarnBg : PPCWell)));
    pp_center(tag, tr, tf, pp_col(info ? PPCInfoFg : (warn ? PPCWarnFg : PPCMuted)));
    pp_line(_r.appName.length ? _r.appName : tag, NSMakeRect(PP_PAD, PP_BIN, NSMinX(tr) - 8 - PP_PAD, 22), pp_fn(14, NSFontWeightSemibold), pp_col(PPCText), 16);
    NSString *when = self.whenStr, *stats = self.statsStr, *meta = (when.length && stats.length) ? [NSString stringWithFormat:@"%@ · %@", when, stats] : (when.length ? when : stats);
    pp_line(meta, NSMakeRect(PP_PAD, 30, w - PP_PAD * 2, 16), pp_mf(11.5, NSFontWeightRegular), pp_col(PPCFaint), 16);
    if (!NSIsEmptyRect(_segR)) pp_fill(_segR, PP_R2, pp_col(PPCWell));
    if (!_r.kind) return;
    NSImage *im = _r.img; CGFloat imgH = NSHeight(_picR);
    if (!im || im.size.width <= 0 || im.size.height <= 0) {
        pp_fill(_picR, PP_R2, pp_col(PPCWell));
        pp_draw_sym(warn ? @"film" : @"photo", 22, NSFontWeightRegular, pp_col(PPCFaint), NSMakeRect(NSMinX(_picR), NSMidY(_picR) - 22, NSWidth(_picR), 26));
        pp_center(warn ? @"Loading video preview…" : @"Preview unavailable", NSMakeRect(NSMinX(_picR), NSMidY(_picR) + 6, NSWidth(_picR), 18), pp_fn(11.5, NSFontWeightRegular), pp_col(PPCFaint));
    } else {
        CGFloat sc = MIN(NSWidth(_picR) / im.size.width, NSHeight(_picR) / im.size.height);
        CGFloat fw = round(im.size.width * sc), fh = round(im.size.height * sc); imgH = fh;
        NSRect well = NSMakeRect(NSMinX(_picR), NSMinY(_picR), NSWidth(_picR), fh), dst = NSMakeRect(round(NSMidX(_picR) - fw * 0.5), NSMinY(_picR), fw, fh);
        pp_fill(well, PP_R2, pp_col(PPCWell));
        [NSGraphicsContext saveGraphicsState]; pp_clip(well, PP_R2);
        NSGraphicsContext.currentContext.imageInterpolation = NSImageInterpolationHigh;
        [im drawInRect:dst fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1 respectFlipped:YES hints:nil];
        [NSGraphicsContext restoreGraphicsState]; pp_stroke(well, PP_R2, 0.5, pp_col(PPCHair));
        if (warn) {
            NSRect bg = NSMakeRect(round(NSMidX(dst) - 18), round(NSMidY(dst) - 18), 36, 36);
            [hg_rgba(0, 0.55) setFill]; [[NSBezierPath bezierPathWithOvalInRect:bg] fill];
            pp_draw_sym(@"play.fill", 14, NSFontWeightSemibold, hg_rgba(0xFFFFFF, 0.96), NSOffsetRect(bg, 1, 0));
        }
    }
    CGFloat cy = NSMinY(_picR) + imgH + 12, maxH = NSMinY(_bPaste.frame) - 10 - cy;
    NSString *cap = _r.fullText.length ? _r.fullText : (_r.title.length ? _r.title : _r.previewPath.lastPathComponent);
    if (cap.length && maxH >= 16) {
        NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init]; ps.minimumLineHeight = ps.maximumLineHeight = 20; ps.lineBreakMode = NSLineBreakByWordWrapping;
        [cap drawWithRect:NSMakeRect(PP_PAD, cy, w - PP_PAD * 2, MIN(maxH, 60)) options:(NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingTruncatesLastVisibleLine)
               attributes:@{NSFontAttributeName: pp_fn(_r.fullText.length ? 13.5 : 12, NSFontWeightRegular), NSForegroundColorAttributeName: pp_col(_r.fullText.length ? PPCText : PPCMuted), NSParagraphStyleAttributeName: ps} context:nil];
    }
}
@end
// ---- Card content (transparent over HexPPStage's glass; draws its own flat body in snapshot mode) ----
@interface HexPPCard : NSView
@property (nonatomic) BOOL snap, empty, focused, hasQ, hasRaw, multiScope;
@property (nonatomic) NSUInteger totalN, shownN; @property (nonatomic, copy) NSString *countText; @property (nonatomic, copy) void (^onClickSearch)(void);
@property (nonatomic, strong) NSTextField *search; @property (nonatomic, strong) NSButton *clearBtn; @property (nonatomic, strong) NSMutableArray<HexPPBtn *> *chips;
@property (nonatomic, strong) HexPPScroll *railSV; @property (nonatomic, strong) HexPPRail *rail; @property (nonatomic, strong) HexPPSticky *sticky; @property (nonatomic, strong) HexPPInspector *insp;
- (instancetype)initSnap:(BOOL)snap; - (void)layoutTop; - (NSRect)fieldRect;
@end
@implementation HexPPCard { CGFloat _countX; }
- (instancetype)initSnap:(BOOL)snap {
    if (!(self = [super initWithFrame:NSMakeRect(0, 0, PP_W, PP_H)])) return nil;
    _snap = snap; _chips = [NSMutableArray array];
    self.wantsLayer = YES; self.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    _search = [[NSTextField alloc] initWithFrame:NSZeroRect];
    _search.bordered = _search.bezeled = _search.drawsBackground = NO; _search.focusRingType = NSFocusRingTypeNone;
    _search.font = pp_fn(15, NSFontWeightRegular); _search.textColor = pp_col(PPCText);
    _search.placeholderAttributedString = [[NSAttributedString alloc] initWithString:@"Type to filter" attributes:@{NSFontAttributeName: _search.font, NSForegroundColorAttributeName: pp_col(PPCFaint)}];
    _search.cell.wraps = NO; _search.cell.scrollable = YES;
    _clearBtn = [[NSButton alloc] initWithFrame:NSZeroRect]; _clearBtn.bordered = NO; _clearBtn.title = @""; _clearBtn.image = [[NSImage imageWithSystemSymbolName:@"xmark.circle.fill" accessibilityDescription:@"Clear filter"] imageWithSymbolConfiguration:[NSImageSymbolConfiguration configurationWithPointSize:13 weight:NSFontWeightRegular]]; _clearBtn.contentTintColor = pp_col(PPCMuted); _clearBtn.focusRingType = NSFocusRingTypeNone; _clearBtn.hidden = YES;
    _railSV = [[HexPPScroll alloc] initWithFrame:NSMakeRect(0, PP_SH, PP_RW, PP_BH)]; _railSV.wantsLayer = YES;
    _railSV.drawsBackground = _railSV.autohidesScrollers = NO; _railSV.hasVerticalScroller = YES; _railSV.borderType = NSNoBorder;
    _railSV.scrollerStyle = NSScrollerStyleOverlay; _railSV.contentView.postsBoundsChangedNotifications = YES;
    _rail = [[HexPPRail alloc] initWithFrame:NSMakeRect(0, 0, PP_RW, PP_BH)]; _railSV.documentView = _rail;
    _sticky = [[HexPPSticky alloc] initWithFrame:NSMakeRect(0, PP_SH, PP_RW, PP_DH)]; _sticky.wheelTarget = _railSV; _sticky.hidden = YES;
    _insp = [[HexPPInspector alloc] initWithFrame:NSMakeRect(PP_RW, PP_SH, PP_W - PP_RW - PP_IN, PP_H - PP_SH - PP_IN)];
    for (NSView *v in @[_search, _clearBtn, _railSV, _sticky, _insp]) [self addSubview:v];
    return self; }
- (BOOL)isFlipped { return YES; }
- (NSRect)fieldRect { return NSMakeRect(PP_IN, PP_IN, PP_W - PP_IN * 2, PP_SH - PP_IN * 2); }
- (void)mouseDown:(NSEvent *)e { NSPoint p = [self convertPoint:e.locationInWindow fromView:nil]; if (p.y < PP_SH && p.x < _countX && _onClickSearch) { _onClickSearch(); return; } [super mouseDown:e]; }
- (void)layoutTop {
    NSRect f = self.fieldRect; CGFloat rx = NSMaxX(f) - PP_CHIN;
    for (NSInteger i = (NSInteger)_chips.count - 1; i >= 0; i--) { HexPPBtn *b = _chips[i]; CGFloat bw = b.fitW; b.frame = NSMakeRect(rx - bw, NSMinY(f) + PP_CHIN, bw, PP_CH); rx -= bw + 2; }
    CGFloat cw = _countText.length ? ceil([_countText sizeWithAttributes:@{NSFontAttributeName: pp_mf(11.5, NSFontWeightRegular)}].width) : 0;
    rx -= (cw > 0 ? 10 + cw : 4); _countX = rx;
    // The cell pads its text by 2 pt, which lines the query up with the row titles.
    CGFloat fx = PP_TX - 2, fw = MAX(60, rx - 8 - (_hasQ ? 24 : 0) - fx), sh = ceil(_search.cell.cellSize.height);
    _search.frame = NSMakeRect(fx, round(NSMidY(f) - sh * 0.5), fw, sh); _clearBtn.hidden = !_hasQ; _clearBtn.frame = NSMakeRect(fx + fw + 2, NSMidY(f) - 10, 20, 20);
    [self setNeedsDisplay:YES]; }
- (void)drawRect:(NSRect)d {
    (void)d; NSRect f = self.fieldRect;
    if (_snap) { pp_fill(self.bounds, PP_RAD, pp_col(PPCBg)); pp_stroke(self.bounds, PP_RAD, 0.5, hg_white(0.22)); }
    pp_fill(f, PP_R1, pp_col(PPCField));
    pp_draw_sym(@"magnifyingglass", 14, NSFontWeightMedium, pp_col(PPCMuted), NSMakeRect(PP_IN + PP_RPX, NSMinY(f), PP_DIG, NSHeight(f)));
    if (_countText.length) pp_line(_countText, NSMakeRect(_countX, NSMinY(f), 120, NSHeight(f)), pp_mf(11.5, NSFontWeightRegular), pp_col(PPCFaint), 0);
    if (_empty) {
        CGFloat cy = round(PP_SH + PP_BH * 0.5);
        pp_draw_sym(@"magnifyingglass", 26, NSFontWeightRegular, pp_col(PPCFaint), NSMakeRect(0, cy - 48, PP_W, 32));
        pp_center(_totalN ? @"No matches" : @"Nothing here yet", NSMakeRect(0, cy - 4, PP_W, 20), pp_fn(15, NSFontWeightMedium), pp_col(PPCText));
        if (_totalN) pp_center(@"Press Esc to clear filter", NSMakeRect(0, cy + 18, PP_W, 16), pp_fn(12, NSFontWeightRegular), pp_col(PPCFaint));
    }
    CGFloat fy = PP_H - PP_FH; __block CGFloat hx = PP_PAD;
    NSDictionary *ka = @{NSFontAttributeName: pp_mf(11, NSFontWeightMedium), NSForegroundColorAttributeName: pp_col(PPCMuted)};
    NSDictionary *la = @{NSFontAttributeName: pp_fn(11, NSFontWeightRegular), NSForegroundColorAttributeName: pp_col(PPCFaint)};
    void (^hint)(NSString *, NSString *) = ^(NSString *k, NSString *l) {
        NSSize kz = [k sizeWithAttributes:ka], lz = [l sizeWithAttributes:la];
        [k drawAtPoint:NSMakePoint(hx, round(fy + (PP_FH - kz.height) * 0.5)) withAttributes:ka];
        [l drawAtPoint:NSMakePoint(hx + kz.width + 4, round(fy + (PP_FH - lz.height) * 0.5)) withAttributes:la];
        hx += kz.width + 4 + lz.width + 14;
    };
    // Kept to the rail's width: the preview pane runs down to the panel's bottom corner.
    if (!_hasQ && _shownN) { NSUInteger last = MIN(_shownN, (NSUInteger)9); hint(last == 1 ? @"1" : [NSString stringWithFormat:@"1–%lu", (unsigned long)last], @"Paste"); }
    if (_hasRaw) hint(@"⇥", _insp.showRaw ? @"Cleaned" : @"Raw");
    if (_multiScope && !_focused) hint(@"←→", @"Filter");
    hint(@"esc", _hasQ ? @"Clear" : @"Close");
}
@end
// ---- Controller (weak card/stage -> zero retain cycles in both live and snapshot mode) ----
@interface HexPPCtrl : NSObject <NSTextFieldDelegate>
@property (nonatomic, strong) NSPanel *panel; @property (nonatomic, weak) HexPPStage *stage; @property (nonatomic, weak) HexPPCard *card;
@property (nonatomic, strong) NSArray<HexPPRow *> *all, *filt; @property (nonatomic, strong) NSArray<NSNumber *> *scopes;
@property (nonatomic) PPScope scope; @property (nonatomic) NSUInteger sel; @property (nonatomic, copy) NSString *query;
@property (nonatomic, strong) id keyMon, resignObs, boundsObs; @property (nonatomic, strong) NSRunningApplication *prevApp;
@property (nonatomic) uint64_t animGen, activeGen, copyGen; @property (nonatomic) BOOL uiOpen;
@end
static HexPPCtrl *g_ctrl = nil;

@implementation HexPPCtrl
- (void)dealloc { [self stopMon]; if (_boundsObs) [[NSNotificationCenter defaultCenter] removeObserver:_boundsObs]; }
- (void)stopMon { if (_keyMon) { [NSEvent removeMonitor:_keyMon]; _keyMon = nil; } if (_resignObs) { [[NSNotificationCenter defaultCenter] removeObserver:_resignObs]; _resignObs = nil; } }
- (HexPPCard *)buildCard:(BOOL)snap {
    HexPPCard *c = [[HexPPCard alloc] initSnap:snap]; __weak HexPPCtrl *ws = self;
    c.search.delegate = self; c.clearBtn.target = self; c.clearBtn.action = @selector(clearSearch:);
    c.onClickSearch = ^{ [ws focusSearch:nil]; }; c.rail.onPick = ^(NSUInteger i, BOOL a) { [ws pickRow:i act:a]; }; c.insp.onAct = ^(NSInteger k) { [ws onAct:k]; };
    self.card = c; if (_boundsObs) [[NSNotificationCenter defaultCenter] removeObserver:_boundsObs];
    _boundsObs = [[NSNotificationCenter defaultCenter] addObserverForName:NSViewBoundsDidChangeNotification object:c.railSV.contentView queue:[NSOperationQueue mainQueue] usingBlock:^(NSNotification *n) { (void)n; [ws syncSticky]; }];
    return c; }
- (void)ensurePanel {
    if (_panel) return;
    CGFloat pw = PP_W + PP_OUT_X * 2.0, ph = PP_H + PP_OUT_TOP + PP_OUT_BOT;
    HexPPPanel *p = [[HexPPPanel alloc] initWithContentRect:NSMakeRect(0, 0, pw, ph) styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel) backing:NSBackingStoreBuffered defer:NO];
    p.opaque = p.hasShadow = p.becomesKeyOnlyIfNeeded = p.hidesOnDeactivate = p.movableByWindowBackground = NO; p.backgroundColor = [NSColor clearColor];
    p.worksWhenModal = p.acceptsMouseMovedEvents = YES; p.level = NSFloatingWindowLevel; p.animationBehavior = NSWindowAnimationBehaviorNone;
    p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    HexPPStage *st = [[HexPPStage alloc] initWithCard:[self buildCard:NO] radius:PP_RAD glass:YES];
    __weak HexPPCtrl *ws = self;
    st.onOutsideClick = ^{ HexPPCtrl *s = ws; if (s && s.uiOpen) [s emit:4 close:YES]; };
    p.appearance = self.card.appearance; p.contentView = st; _panel = p; _stage = st; }
- (void)rebuildScopes {
    NSMutableArray<NSNumber *> *sc = [NSMutableArray arrayWithObjects:@(PPScopeAll), @(PPScopeDict), nil];
    BOOL has[4] = {0}; for (HexPPRow *r in _all) if (r.kind <= 3) has[r.kind] = YES;
    if (has[1]) [sc addObject:@(PPScopeShot)]; if (has[2]) [sc addObject:@(PPScopeVid)]; if (has[3]) [sc addObject:@(PPScopeAnnot)];
    _scopes = [sc copy]; HexPPCard *c = self.card;
    for (NSView *b in c.chips) [b removeFromSuperview]; [c.chips removeAllObjects];
    for (NSNumber *n in _scopes) {
        PPScope s = (PPScope)n.integerValue;
        HexPPBtn *b = pp_btn(pp_scope(s), nil, s == _scope ? PPBtnSeg : PPBtnGhost, self, @selector(onChip:));
        b.tag = s; b.rad = PP_RCHIP;
        [c addSubview:b]; [c.chips addObject:b];
    }
}
- (void)refilterKeep:(NSInteger)keep top:(BOOL)top {
    NSString *q = _query ?: @""; NSArray<NSString *> *terms = pp_tokens(q.lowercaseString);
    NSMutableArray<HexPPRow *> *out = [NSMutableArray arrayWithCapacity:_all.count];
    for (HexPPRow *r in _all) {
        if (_scope != PPScopeAll && (NSInteger)(r.kind + 1) != _scope) continue;
        BOOL ok = YES; for (NSString *t in terms) if ([r.haystack rangeOfString:t].location == NSNotFound) { ok = NO; break; }
        if (ok) [out addObject:r];
    }
    _filt = [out copy]; _sel = 0;
    if (keep >= 0) for (NSUInteger i = 0; i < _filt.count; i++) if ((NSInteger)_filt[i].origIdx == keep) { _sel = i; break; }
    HexPPCard *c = self.card; BOOL hasQ = q.length > 0, nar = hasQ || _scope != PPScopeAll;
    c.empty = !_filt.count; c.hasQ = hasQ; c.totalN = _all.count; c.shownN = _filt.count; c.multiScope = _scopes.count > 1;
    c.countText = nar ? [NSString stringWithFormat:@"%lu of %lu", (unsigned long)_filt.count, (unsigned long)_all.count]
                      : (_all.count == 1 ? @"1 item" : [NSString stringWithFormat:@"%lu items", (unsigned long)_all.count]);
    for (HexPPBtn *b in c.chips) { b.kind = ((PPScope)b.tag == _scope) ? PPBtnSeg : PPBtnGhost; [b setNeedsDisplay:YES]; }
    c.railSV.hidden = c.insp.hidden = c.empty; c.rail.showDigits = !hasQ;
    [c.rail setRows:_filt]; c.rail.selIdx = _sel; [self syncInsp];
    if (top && _sel < 5) { [c.railSV.contentView scrollToPoint:NSZeroPoint]; [c.railSV reflectScrolledClipView:c.railSV.contentView]; }
    else [self revealSel];
    [self syncSticky]; [c layoutTop]; }
- (void)syncInsp {
    HexPPCard *c = self.card; HexPPRow *r = _sel < _filt.count ? _filt[_sel] : nil;
    [c.insp showRow:r]; c.hasRaw = (r && r.hasRaw); [c setNeedsDisplay:YES]; }
- (void)syncSticky {
    HexPPCard *c = self.card; if (c.empty) { c.sticky.hidden = YES; c.rail.pinnedDay = -1; return; }
    NSString *lbl = nil; NSInteger di = -1; CGFloat push = 0, fade = 0, sy = c.railSV.contentView.bounds.origin.y;
    [c.rail stickyAt:sy label:&lbl day:&di push:&push fade:&fade];
    pp_edge_fade(c.railSV, lbl && sy > 0 ? PP_DH + push : 0, lbl ? fade : MIN(PP_FADE, MAX(0, sy)), PP_FADE);
    if (c.rail.pinnedDay != di) { c.rail.pinnedDay = di; [c.rail setNeedsDisplay:YES]; } c.sticky.hidden = !lbl; if (!lbl) return;
    c.sticky.label = lbl; c.sticky.push = push; [c.sticky setNeedsDisplay:YES]; }
- (void)revealSel {
    HexPPCard *c = self.card; if (c.empty || _sel >= _filt.count) return;
    NSRect r = [c.rail rectForRow:_sel]; if (NSIsEmptyRect(r)) return;
    NSClipView *cv = c.railSV.contentView; NSRect vis = cv.bounds;
    CGFloat tp = c.rail.hasDays ? (PP_DH + PP_FADE) : PP_FADE, mx = MAX(0, NSHeight(c.rail.frame) - NSHeight(vis)), ty = vis.origin.y;
    if (NSMinY(r) < NSMinY(vis) + tp) ty = MAX(0, NSMinY(r) - tp);
    else if (NSMaxY(r) > NSMaxY(vis) - PP_FADE) ty = MIN(mx, NSMaxY(r) - NSHeight(vis) + PP_FADE);
    if (fabs(ty - vis.origin.y) > 0.5) { [cv scrollToPoint:NSMakePoint(0, ty)]; [c.railSV reflectScrolledClipView:cv]; [self syncSticky]; }
}
- (void)populate:(NSArray<HexPPRow *> *)rows sel:(NSUInteger)sel {
    _all = [rows copy] ?: @[]; _scope = PPScopeAll; _query = @"";
    HexPPCard *c = self.card; c.search.stringValue = @""; c.insp.showRaw = c.insp.copied = NO;
    [c.insp refresh];
    NSInteger keep = _all.count ? (NSInteger)_all[MIN(sel, _all.count - 1)].origIdx : -1;
    [self rebuildScopes]; [self refilterKeep:keep top:YES]; }
- (void)showRows:(NSArray<HexPPRow *> *)rows sel:(NSUInteger)sel {
    if (!rows.count) return;
    [self ensurePanel]; _uiOpen = YES; _animGen++; _copyGen++;
    NSPoint mp = [NSEvent mouseLocation]; NSScreen *scr = nil;
    for (NSScreen *s in [NSScreen screens]) if (NSMouseInRect(mp, s.frame, NO)) { scr = s; break; }
    NSRect vf = (scr ?: [NSScreen mainScreen] ?: [NSScreen screens].firstObject).visibleFrame;
    if (NSIsEmptyRect(vf)) vf = NSMakeRect(0, 0, 1440, 900);
    CGFloat pw = PP_W + PP_OUT_X * 2.0, ph = PP_H + PP_OUT_TOP + PP_OUT_BOT;
    [_panel setFrame:NSMakeRect(round(NSMidX(vf) - PP_W * 0.5) - PP_OUT_X, round(NSMidY(vf) - PP_H * 0.5) - PP_OUT_BOT, pw, ph) display:NO];
    [self populate:rows sel:sel];
    [_panel makeFirstResponder:nil]; self.card.focused = NO; [self stopMon]; __weak HexPPCtrl *ws = self;
    _keyMon = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown handler:^NSEvent *(NSEvent *e) { HexPPCtrl *s = ws; return (s && s.uiOpen && e.window == s.panel && [s handleKey:e]) ? nil : e; }];
    _resignObs = [[NSNotificationCenter defaultCenter] addObserverForName:NSWindowDidResignKeyNotification object:_panel queue:[NSOperationQueue mainQueue] usingBlock:^(NSNotification *n) { (void)n; HexPPCtrl *s = ws; if (s && s.uiOpen) { s.prevApp = nil; [s emit:4 close:YES]; } }];
    NSRunningApplication *fr = [NSWorkspace sharedWorkspace].frontmostApplication; if (fr && fr.processIdentifier != getpid()) _prevApp = fr;
    // Non-activating key panel: omit [NSApp activate] so the target app stays frontmost
    // and immediately regains key focus on dismiss when pasting.
    _panel.ignoresMouseEvents = NO; _panel.alphaValue = 1;
    [_panel makeKeyAndOrderFront:nil];
    [_stage animateOpen];
}
- (void)restorePrevApp:(NSRunningApplication *)res {
    if (!res || res.terminated) return;
    if (NSApp) [NSApp yieldActivationToApplication:res];
    if (!res.isActive) [res activateWithOptions:0];
}
- (void)dismissAnimated:(BOOL)animated {
    NSRunningApplication *res = _prevApp; _prevApp = nil;
    if (!_uiOpen && !_panel.isVisible) { [self stopMon]; _all = _filt = @[]; [self.card.rail setRows:@[]]; [self.card.insp showRow:nil]; return; }
    _uiOpen = NO; uint64_t gen = ++_animGen; _copyGen++; [self stopMon];
    _panel.ignoresMouseEvents = YES;
    if (_panel.isKeyWindow) [_panel resignKeyWindow];
    __weak HexPPCtrl *ws = self;
    void (^finish)(void) = ^{
        HexPPCtrl *s = ws; if (!s || s.animGen != gen) return;
        [s.panel orderOut:nil]; [s.stage resetTransform];
        s.all = s.filt = @[]; [s.card.rail setRows:@[]]; [s.card.insp showRow:nil];
    };
    if (animated && _stage && _panel.isVisible) {
        [self restorePrevApp:res];
        [_stage animateClose:finish];
    } else {
        [_panel orderOut:nil];
        [self restorePrevApp:res];
        dispatch_async(dispatch_get_main_queue(), finish);
    }
}
- (void)dismiss { [self dismissAnimated:YES]; }
- (void)onChip:(NSButton *)b { if ((PPScope)b.tag != _scope) { _scope = (PPScope)b.tag; [self refilterKeep:-1 top:YES]; } }
- (void)stepScope:(NSInteger)d {
    if (_scopes.count <= 1) return;
    NSUInteger c = [_scopes indexOfObject:@(_scope)];
    PPScope n = (PPScope)_scopes[(NSUInteger)MAX(0, MIN((NSInteger)_scopes.count - 1, (NSInteger)(c == NSNotFound ? 0 : c) + d))].integerValue;
    if (n != _scope) { _scope = n; [self refilterKeep:-1 top:YES]; } }
- (void)clearSearch:(id)s { (void)s; self.card.search.stringValue = @""; _query = @""; if (_panel) [_panel makeFirstResponder:nil]; self.card.focused = NO; [self refilterKeep:-1 top:YES]; }
- (BOOL)searchFocused { NSResponder *fr = _panel.firstResponder; return fr && self.card.search && (fr == self.card.search || ([fr isKindOfClass:[NSTextView class]] && ((NSTextView *)fr).delegate == (id)self.card.search)); }
- (void)focusSearch:(NSString *)ch {
    if (!_panel || !self.card.search) return;
    if (ch.length) { self.card.search.stringValue = [self.card.search.stringValue stringByAppendingString:ch]; _query = self.card.search.stringValue ?: @""; [self refilterKeep:-1 top:YES]; }
    [_panel makeFirstResponder:self.card.search];
    NSText *ed = [_panel fieldEditor:NO forObject:self.card.search]; if (ed) ed.selectedRange = NSMakeRange(self.card.search.stringValue.length, 0);
    self.card.focused = YES; [self.card setNeedsDisplay:YES]; }
- (void)controlTextDidBeginEditing:(NSNotification *)n { (void)n; self.card.focused = YES; NSText *ed = [_panel fieldEditor:NO forObject:self.card.search]; if ([ed isKindOfClass:[NSTextView class]]) ((NSTextView *)ed).insertionPointColor = pp_col(PPCAccent); [self.card setNeedsDisplay:YES]; }
- (void)controlTextDidEndEditing:(NSNotification *)n { (void)n; self.card.focused = NO; [self.card setNeedsDisplay:YES]; }
- (void)controlTextDidChange:(NSNotification *)n { (void)n; _query = self.card.search.stringValue ?: @""; [self refilterKeep:(_sel < _filt.count ? (NSInteger)_filt[_sel].origIdx : -1) top:YES]; }
- (void)selectIdx:(NSUInteger)i { if (!_filt.count) return; i = MIN(i, _filt.count - 1); if (_sel == i) return; _sel = i; self.card.rail.selIdx = i; [self syncInsp]; [self revealSel]; }
- (void)move:(NSInteger)d { if (_filt.count) [self selectIdx:(NSUInteger)MAX(0, MIN((NSInteger)_filt.count - 1, (NSInteger)_sel + d))]; }
- (void)pickRow:(NSUInteger)i act:(BOOL)a { if (_panel && self.searchFocused) { [_panel makeFirstResponder:nil]; self.card.focused = NO; } [self selectIdx:i]; if (a) [self onAct:1]; }
- (void)onAct:(NSInteger)k {
    if (k == 12) { [self.card.rail setNeedsDisplay:YES]; return; }
    if (k == 10 || k == 11) { self.card.insp.showRaw = (k == 11); [self syncInsp]; return; }
    if (_sel >= _filt.count) return;
    HexPPRow *r = _filt[_sel]; BOOL raw = r.hasRaw && self.card.insp.showRaw;
    if (k == 1) [self emit:raw ? 5u : 1u close:YES];
    else if (k == 3 && r.kind) [self emit:3u close:YES];
    else if (k == 2) {
        [self emit:raw ? 6u : 2u close:NO]; self.card.insp.copied = YES; [self.card.insp refresh];
        uint64_t cg = ++_copyGen; __weak HexPPCtrl *ws = self;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(1.1 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{ HexPPCtrl *s = ws; if (s && s.copyGen == cg) { s.card.insp.copied = NO; [s.card.insp refresh]; } });
    }
}
- (void)emit:(uint64_t)act close:(BOOL)close {
    if (!_uiOpen) return;
    if (act != 4u && _sel >= _filt.count) return;
    uint64_t orig = _sel < _filt.count ? (uint64_t)_filt[_sel].origIdx : UINT64_MAX;
    uint64_t agen = _activeGen; BOOL wake = NO;
    BOOL instant = (act == 1u || act == 5u);
    if (close) [self dismissAnimated:!instant];
    pthread_mutex_lock(&g_lock); if (g_open && agen == g_gen) { g_act = act; g_act_idx = orig; if (close) { g_open = 0; g_gen++; } wake = YES; } pthread_mutex_unlock(&g_lock);
    if (wake) hex_mac_wake_ui(); }
- (BOOL)handleKey:(NSEvent *)e {
    if (!_uiOpen || e.type != NSEventTypeKeyDown) return NO;
    NSEventModifierFlags m = e.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
    BOOL cmd = (m & NSEventModifierFlagCommand) != 0, sh = (m & NSEventModifierFlagShift) != 0, foc = self.searchFocused;
    if (m & (NSEventModifierFlagOption | NSEventModifierFlagControl)) return NO;
    unsigned short kc = e.keyCode;
    if (cmd) {
        if (sh) return NO;
        NSString *ch = (e.characters.length ? e.characters : e.charactersIgnoringModifiers).lowercaseString;
        if ([ch isEqualToString:@"c"]) { NSText *ed = foc ? [_panel fieldEditor:NO forObject:self.card.search] : nil; if (ed && ed.selectedRange.length) return NO; [self onAct:2]; return YES; }
        if ([ch isEqualToString:@"o"]) { [self onAct:3]; return YES; }
        if (kc == 36 || kc == 76) { [self onAct:1]; return YES; }
        return NO;
    }
    if (kc == 53) { if (_query.length) [self clearSearch:nil]; else [self emit:4 close:YES]; return YES; }
    if (kc == 126 || kc == 125) { [self move:kc == 125 ? 1 : -1]; return YES; }
    if (kc == 36 || kc == 76) { [self onAct:1]; return YES; }
    if (kc == 48 && !sh && self.card.hasRaw) { [self onAct:self.card.insp.showRaw ? 10 : 11]; return YES; }
    if (foc) return NO;
    if (kc == 123 || kc == 124) { [self stepScope:kc == 123 ? -1 : 1]; return YES; }
    if (kc == 51 && _query.length) { self.card.search.stringValue = _query = [_query substringToIndex:_query.length - 1]; [self refilterKeep:-1 top:YES]; [self focusSearch:nil]; return YES; }
    NSString *cs = e.characters; if (!cs.length) return NO;
    unichar ch = [cs characterAtIndex:0];
    if (!sh && (ch == 'j' || ch == 'k')) { [self move:ch == 'j' ? 1 : -1]; return YES; }
    if (!sh && !_query.length && ch >= '1' && ch <= '9') { NSUInteger i = (NSUInteger)(ch - '1'); if (i < _filt.count) { [self selectIdx:i]; [self onAct:1]; } return YES; }
    if (ch == '/') { [self focusSearch:nil]; return YES; }
    if (ch >= 0x20 && ch != 0x7F && !(ch >= 0xF700 && ch <= 0xF8FF)) { [self focusSearch:cs]; return YES; }
    return NO; } @end
// ---- TSV parser (6 required + optional day_label, raw_text, app_name, stats, at_ms) ----
static NSString *pp_unesc(const uint8_t *p, uint64_t n, uint64_t cap) {
    NSMutableData *o = [NSMutableData dataWithCapacity:(NSUInteger)MIN(n, cap) + 8];
    for (uint64_t i = 0, mx = cap + 8; i < n && (uint64_t)o.length < mx; i++) {
        uint8_t c = p[i];
        if (c == '\\' && i + 1 < n) { uint8_t x = p[i + 1], r = x == 'n' ? '\n' : (x == 'r' ? '\r' : (x == 't' ? '\t' : (x == '\\' ? '\\' : 0))); if (r) { [o appendBytes:&r length:1]; i++; continue; } }
        [o appendBytes:&c length:1];
    }
    uint64_t k = hex_utf8_safe_prefix(o.bytes, o.length, cap);
    return k ? ([[NSString alloc] initWithBytes:o.bytes length:(NSUInteger)k encoding:NSUTF8StringEncoding] ?: @"") : @""; }
static uint64_t pp_u64(const uint8_t *p, uint64_t n) { uint64_t v = 0; for (uint64_t i = 0; i < n && i < 20 && p[i] >= '0' && p[i] <= '9'; i++) v = v * 10 + (uint64_t)(p[i] - '0'); return v; }
static NSArray<HexPPRow *> *pp_parse(NSData *data, BOOL snap) {
    const uint8_t *b = data.bytes; uint64_t n = data.length, pos = 0, lineIdx = 0;
    NSMutableArray<HexPPRow *> *rows = [NSMutableArray array]; NSCharacterSet *ws = [NSCharacterSet whitespaceAndNewlineCharacterSet];
    while (pos < n && rows.count < PP_MAX_ROWS) {
        uint64_t end = pos; while (end < n && b[end] != '\n') end++;
        uint64_t len = ((end > pos && b[end - 1] == '\r') ? end - 1 : end) - pos;
        if (!len) { if (end >= n) break; pos = end + 1; continue; }
        const uint8_t *ln = b + pos; uint64_t st[11], fl[11], cur = 0; int c = 0;
        for (uint64_t i = 0; i <= len && c < 11; i++) if (i == len || ln[i] == '\t') { st[c] = cur; fl[c] = i - cur; c++; cur = i + 1; }
        if (c < 6) return @[];
        HexPPRow *r = [[HexPPRow alloc] init]; r.origIdx = (NSUInteger)(lineIdx++); uint64_t k = pp_u64(ln + st[0], fl[0]); r.kind = k <= 3 ? k : 0;
        r.rowId = pp_unesc(ln + st[1], fl[1], 256); r.title = pp_unesc(ln + st[2], fl[2], 1024); r.subtitle = pp_unesc(ln + st[3], fl[3], 512);
        NSString *path = memchr(ln + st[4], 0, (size_t)fl[4]) ? @"" : pp_unesc(ln + st[4], fl[4], 2048);
        if ([path rangeOfString:@"\0"].location != NSNotFound) path = @"";
        BOOL isDir = NO; if (path.length && [[NSFileManager defaultManager] fileExistsAtPath:path isDirectory:&isDir] && isDir) path = [path stringByAppendingPathComponent:@"contact-sheet.png"];
        r.previewPath = path; r.fullText = pp_unesc(ln + st[5], fl[5], 1u << 20);
        r.dayLabel = c >= 7 ? pp_unesc(ln + st[6], fl[6], 64) : @""; r.rawText = c >= 8 ? pp_unesc(ln + st[7], fl[7], 1u << 20) : @"";
        r.appName = c >= 9 ? pp_unesc(ln + st[8], fl[8], 128) : @""; r.stats = c >= 10 ? pp_unesc(ln + st[9], fl[9], 128) : @"";
        int64_t atMs = c >= 11 ? (int64_t)pp_u64(ln + st[10], fl[10]) : 0;
        if (!snap && atMs > 0) r.dayLabel = pp_local_day(atMs); else if (!r.dayLabel.length && c < 7) r.dayLabel = pp_infer_day(r.subtitle);
        NSString *disp = [pp_tokens(r.title.length ? r.title : r.fullText) componentsJoinedByString:@" "]; r.dispTitle = disp.length ? disp : pp_kind(r.kind);
        if (!r.kind && r.rawText.length) { NSString *rt = [r.rawText stringByTrimmingCharactersInSet:ws], *ft = [r.fullText stringByTrimmingCharactersInSet:ws]; r.hasRaw = rt.length && ![rt isEqualToString:ft]; }
        r.haystack = [[NSString stringWithFormat:@"%@\n%@\n%@\n%@\n%@", r.title, r.fullText, r.rawText, r.appName, r.subtitle] lowercaseString];
        [rows addObject:r]; pos = end < n ? end + 1 : n;
    }
    return rows; }
// ---- Exported C ABI ----
static uint64_t pp_show_main(NSData *data, uint64_t sel, uint64_t gen) {
    @autoreleasepool {
        if (!NSApp) { pp_drop(gen); return 0; }
        if (pp_gen() != gen) return 0;
        NSArray<HexPPRow *> *rows = pp_parse(data, NO);
        if (!rows.count) { if (g_ctrl && pp_gen() == gen) [g_ctrl dismiss]; pp_drop(gen); return 0; }
        if (!g_ctrl) g_ctrl = [[HexPPCtrl alloc] init];
        g_ctrl.activeGen = gen; [g_ctrl showRows:rows sel:(NSUInteger)sel]; return 1;
    }
}
uint64_t hex_mac_paste_picker_open(const uint8_t *rows_tsv, uint64_t len, uint64_t selected_idx) {
    if (!rows_tsv || !len || len > (4u << 20)) return 0;
    @autoreleasepool {
        NSData *data = [NSData dataWithBytes:rows_tsv length:(NSUInteger)len]; if (!data) return 0;
        pthread_mutex_lock(&g_lock); g_act = g_act_idx = 0; g_open = 1; uint64_t s = ++g_seq, g = ++g_gen; pthread_mutex_unlock(&g_lock);
        if (![NSThread isMainThread]) { dispatch_async(dispatch_get_main_queue(), ^{ @autoreleasepool { if (pp_seq_cur(s)) (void)pp_show_main(data, selected_idx, g); } }); return 1; }
        return pp_seq_cur(s) ? pp_show_main(data, selected_idx, g) : 0;
    }
}
uint64_t hex_mac_paste_picker_close(void) {
    pthread_mutex_lock(&g_lock); g_open = g_act = g_act_idx = 0; uint64_t s = ++g_seq, g = ++g_gen; g_cseq = s; pthread_mutex_unlock(&g_lock);
    if (![NSThread isMainThread]) { dispatch_async(dispatch_get_main_queue(), ^{ @autoreleasepool { if (NSApp && s >= pp_seq() && pp_gen() == g && g_ctrl) [g_ctrl dismiss]; } }); return 1; }
    if (!NSApp) return 0;
    if (s >= pp_seq() && pp_gen() == g && g_ctrl) [g_ctrl dismiss]; return 1; }
uint64_t hex_mac_paste_picker_is_open(void) { pthread_mutex_lock(&g_lock); uint64_t v = g_open; pthread_mutex_unlock(&g_lock); return v; }
uint64_t hex_mac_paste_picker_poll(uint64_t *out_words, uint64_t cap) {
    if (!out_words || cap < 2) return 0;
    pthread_mutex_lock(&g_lock); uint64_t a = g_act, i = g_act_idx; g_act = g_act_idx = 0; pthread_mutex_unlock(&g_lock);
    out_words[0] = a; out_words[1] = i; return a; }

#ifdef HEX_PARITY_SNAPSHOT
static char kHexPPSnapKey = 0;
NSView *hex_snap_paste_picker(NSString *rows_tsv, uint64_t selected_idx, BOOL dark);
NSView *hex_snap_paste_picker(NSString *rows_tsv, uint64_t selected_idx, BOOL dark) {
    (void)dark; // The picker is always dark, like the HUD.
    @autoreleasepool { HexPPCtrl *ctrl = [[HexPPCtrl alloc] init]; HexPPCard *card = [ctrl buildCard:YES];
        NSData *data = rows_tsv ? [rows_tsv dataUsingEncoding:NSUTF8StringEncoding] : [NSData data];
        [ctrl populate:(data.length ? pp_parse(data, YES) : @[]) sel:(NSUInteger)selected_idx];
        objc_setAssociatedObject(card, &kHexPPSnapKey, ctrl, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        [card layoutSubtreeIfNeeded]; [card setNeedsDisplay:YES]; return card; } }
#endif
