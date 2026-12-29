// The Annotate island (annot_overlay_mac.m): one piece of glass for recording, processing, saved, sending,
// sent and error, which opens downward into the "Send to" list.
//   - The glass springs, the content dissolves. All a state shows is one group, drawn onto one plate that
//     blurs, shrinks and fades toward the island's middle. It never moves up or down, and is always small
//     enough to fit between walls that are still on their way.
//   - Inside a state only what changes dissolves. The rest rides the walls and stays sharp.
//   - What is on its way out is a picture of itself: it is never drawn again, so nothing that happens to the
//     state it showed can blank or change it.
//   - The light on the rim says what the island is doing: Sanguine and docked at the left while it listens,
//     running round it while it works, clear glass when it is done, and a green kiss when something has been sent.
//   - stepTo: advances every spring and puts the layers where they are, so tests can run any morph on
//     synthetic time. It also says how fast the display link still needs to run.
//   - Zero NSButton subviews, zero sparkle icons.
#ifndef HEX_ANNOT_CAPSULE_VIEW_H
#define HEX_ANNOT_CAPSULE_VIEW_H

#import "annot_capsule_shell.h"
#import "annot_always_popover.h"

// Island modes: recording (0) and hex_mac_annot_capsule_set_result kinds (1..5).
enum { AC_REC = 0, AC_PROCESSING = 1, AC_SAVED = 2, AC_SENDING = 3, AC_SENT = 4, AC_ERROR = 5 };
// What sits in the island without taking clicks. Controls go by their AC_HIT_* code.
enum { AC_EL_CLOCK = 60, AC_EL_METER, AC_EL_BADGE, AC_EL_TITLE, AC_EL_DETAIL };
// How fast frames are still needed: not at all, for a slow loop such as the Undo ring, for the meter, for springs.
enum { AC_FRAMES_NONE = 0, AC_FRAMES_LOOP = 1, AC_FRAMES_METER = 2, AC_FRAMES_SPRING = 3 };

static const CGFloat AC_SAVED_MAX_W = 560.0, AC_TOAST_MAX_W = 520.0;
static const CGFloat AC_NAME_MAX_W = 190.0, AC_SAID_MAX_W = 148.0; // a session's name, and what was said
static const CGFloat AC_THUMB_X = 11.0, AC_THUMB_W = 44.0, AC_THUMB_H = 28.0, AC_THUMB_R = 7.0;
static const CGFloat AC_CHIP_PX = 14.0, AC_CHEVRON_W = 30.0, AC_TEXT_X = 40.0; // a result's words, past its badge
static const CGFloat AC_CLOCK_X = 21.0, AC_X_AIR = 4.0, AC_WORDS_PX = 24.0; // the last on either side of words alone

static inline NSString *ac_clock(uint64_t ms) {
    unsigned long long s = (unsigned long long)(ms / 1000);
    if (s >= 3600) return [NSString stringWithFormat:@"%llu:%02llu:%02llu", s / 3600, (s / 60) % 60, s % 60];
    return [NSString stringWithFormat:@"%llu:%02llu", s / 60, s % 60];
}
// Even widths centre on whole points, so a settled island is sharp on 1x and 2x screens.
static inline CGFloat ac_even(CGFloat w) { return 2.0 * ceil(w * 0.5 - 0.001); }
// "Sent to Docs" is a quiet lead and a name. Anything else is all name.
static inline NSString *ac_lead(NSString *s) {
    for (NSString *l in @[ @"Sent to ", @"Sending to " ]) if (s.length > l.length && [s hasPrefix:l]) return l;
    return @"";
}
static inline CGFloat ac_said_w(NSString *lead, NSString *name) {
    return (lead.length ? hg_line_w(hg_line(lead, HG_F_LEAD)) : 0.0) + hg_text_w(name, HG_F_BODY);
}

@interface HexAnnotElem : NSObject {
@public
    NSInteger el;
    int glyph, oldGlyph;
    NSString *label;
    HgTrack x, w;                 // left edge from the island's middle, and width
    HgTrack swap, hover, press;   // swap: one glyph turning into another, or the badge landing
    double value;                 // how much of the Undo ring is left
    BOOL kept;
}
@end
@implementation HexAnnotElem @end

// Content that comes and goes together, and the layer its plate is shown on.
@interface HexAnnotGroup : NSObject {
@public
    NSInteger mode;
    NSMutableArray<HexAnnotElem *> *elems;
    HgTrack a;                    // presence, from dissolved to crisp
    HgTrack span;                 // the island's width it was laid out for
    double wait;                  // seconds before it starts to appear
    BOOL whole, leaving, stale;   // whole: all a state shows, not a few controls changing inside one
    BOOL rides;                   // leaves from the left wall, and moves with it by `ride`
    HgTrack ride;
    CGPoint pivot;                // what it shrinks toward
    CALayer *layer, *arc;
    AcArt art;                    // all of it, sharp
    double tall;                  // how much of the list `art` shows
    double sigma;                 // how soft the plate on `layer` is, and what it covers
    CGRect area;
}
@end
@implementation HexAnnotGroup
- (instancetype)init {
    self = [super init];
    if (self) { elems = [NSMutableArray array]; layer = hg_still([CALayer layer]); a = hg_at(1.0); stale = YES; }
    return self;
}
- (BOOL)settled { return !leaving && a.x == 1.0 && a.v == 0.0; }
@end

@protocol HexAnnotCapsuleHost <NSObject>
- (void)capsuleHit:(NSInteger)hit shift:(BOOL)shift;
- (void)capsulePointer:(BOOL)inside; // on every pointer move and every frame
- (void)capsuleNeedsFrames;
@end

@interface HexAnnotCapsuleView : NSView {
@public
    NSInteger mode, laidMode;
    NSString *title, *detail;
    id thumb;              // a CGImage
    HexAnnotPickerState *picker;
    HexAnnotAlwaysState *alwaysPop;
    NSInteger alwaysState; // 0 = hidden, 1 = "Always…", 2 = "Always ✓"
    uint64_t undoWindowMs, undoUntilMs, undoHeldLeftMs, elapsedMs;
    BOOL undoHeld, recLive, confirmDiscard, dropOpen, alwaysOpen, sheetIsAlways, copied, thumbSlot;
    NSInteger hover, pressed;
    AcStage stage;
    HgMeter meter;
    HexRimMotion rim;
    AcPen pen;
    HgTrack thumbIn;
    HexAnnotShell *shell;
    NSMutableArray<HexAnnotGroup *> *groups;
    HexAnnotGroup *sheet;  // the list; its presence is the picker's
    NSMutableArray<HexAnnotElem *> *want;
    CGFloat sheetW, dropMax, scrollBy, dpp;
    double lastStep, clock;
    NSTrackingArea *track;
}
@property (nonatomic, weak) id<HexAnnotCapsuleHost> host;
- (CGFloat)layoutWithMaxWidth:(CGFloat)maxW animate:(BOOL)anim;
- (void)fitSheet;
- (CGFloat)sheetTall;
- (int)stepTo:(double)nowSec;
- (void)sync;
- (NSRect)shellRect;
- (NSRect)rectOf:(HexAnnotElem *)e;
- (HexAnnotElem *)elem:(NSInteger)el;
- (HexAnnotGroup *)groupShowing:(NSInteger)el;
- (NSInteger)hitAt:(NSPoint)p;
- (void)hoverAt:(NSPoint)p over:(BOOL)over;
- (void)redrawList;
- (void)clear;
- (BOOL)undoActiveAt:(uint64_t)nowMs;
@end
@interface HexAnnotCapsuleView (Paint)
- (void)paint:(HexAnnotGroup *)g ctx:(CGContextRef)ctx;
@end

// Core Animation turns the spinner once it is sharp enough to tell. Until then it is drawn with the rest.
static double ac_arc_show(double q) { return hg_unit((q - 0.55) / 0.40); }
// What hangs from the island's left wall. The rest hangs from its right.
static BOOL ac_from_left(NSInteger el) { return el == AC_HIT_THUMB || (el >= AC_EL_CLOCK && el <= AC_EL_TITLE); }

@implementation HexAnnotCapsuleView
- (instancetype)initWithFrame:(NSRect)f {
    self = [super initWithFrame:f];
    if (self) {
        title = detail = @"";
        picker = [[HexAnnotPickerState alloc] init];
        alwaysPop = [[HexAnnotAlwaysState alloc] init];
        groups = [NSMutableArray array];
        want = [NSMutableArray array];
        dropMax = sheetW = AC_SHEET_W;
        dpp = 2.0;
        laidMode = -1;
        ac_stage_init(&stage, AC_H);
        rim = hex_rim_at_rest(false);
        self.wantsLayer = YES;
        shell = [[HexAnnotShell alloc] initOn:self];
        sheet = [[HexAnnotGroup alloc] init];
        sheet->a = hg_at(0.0);
        sheet->pivot = CGPointMake(0.0, AC_H);
        [shell->ink addSublayer:sheet->layer];
    }
    return self;
}
- (BOOL)isFlipped { return YES; }
- (BOOL)wantsUpdateLayer { return YES; } // nothing of its own to draw: it is all in the shell
- (void)updateLayer {}
- (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }
- (BOOL)mouseDownCanMoveWindow { return NO; }
- (void)viewDidChangeBackingProperties {
    [super viewDidChangeBackingProperties];
    CGFloat to = self.window ? self.window.backingScaleFactor : dpp;
    if (to == dpp || to <= 0.0) return;
    dpp = to;
    for (HexAnnotGroup *g in groups) { g->stale = YES; [g->arc removeFromSuperlayer]; g->arc = nil; }
    sheet->stale = YES;
    [self sync];
}

// ---- Geometry: everything hangs off the island's middle, which stays put while the walls move ----
- (NSRect)shellRect {
    CGFloat k = stage.scale.x, w = stage.w.x * k, h = stage.h.x * k;
    return NSMakeRect(NSMidX(self.bounds) + stage.dx.x - w * 0.5, AC_PAD_TOP + stage.dy.x + stage.rise.x + (1.0 - k) * AC_H * 0.5, w, h);
}
// On its way out, so already as it will be drawn for the last time.
- (BOOL)frozen:(HexAnnotGroup *)g {
    if (!g->art.px) return NO;
    if (g == sheet) return (sheetIsAlways ? alwaysPop->open : picker->open).to == 0.0;
    if (g->leaving) for (HexAnnotElem *e in g->elems) if (e->glyph == AC_G_SPIN) return NO;
    return g->leaving;
}
// How tall the list is drawn: all of it, or as tall as glass that has sprung past it, which its switch rides.
- (CGFloat)sheetTall {
    if ([self frozen:sheet]) return sheet->tall;
    CGFloat all = sheetIsAlways ? alwaysPop->cachedH : picker->cachedH, room = stage.h.x - AC_H;
    return [sheet settled] ? room : MAX(all, room);
}
// How much a group has to shrink to fit between the walls as they are.
- (double)fitOf:(HexAnnotGroup *)g {
    if ([g settled]) return 1.0;
    double drop = hg_unit(stage.round.x);
    if (g == sheet) { // uncovered as it opens, but drawn into the drop as the island leaves
        double in = fmin(hg_unit((stage.h.x - AC_H) / fmax(1.0, [self sheetTall])), ac_fit(stage.w.x, sheetW));
        return 1.0 + (in - 1.0) * drop;
    }
    // A drop's corners are rounder than what is in them allows, so that draws in a little faster than the walls.
    return g->whole && g->span.x > 1.0 ? ac_fit(stage.w.x, g->span.x) * (1.0 - 0.17 * drop) : 1.0;
}
// From a group's own space, measured from the island's middle and top edge, to this view's.
- (CGAffineTransform)poseOf:(HexAnnotGroup *)g {
    NSRect s = [self shellRect];
    double look = g == sheet ? ac_look_sheet(g->a.x) : ac_look_scale(g->a.x);
    double k = stage.scale.x, own = stage.reduced ? 1.0 : fmax(0.05, fmin(look, [self fitOf:g]));
    CGAffineTransform t = CGAffineTransformMake(k, 0.0, 0.0, k, NSMidX(s), NSMinY(s));
    t = CGAffineTransformScale(CGAffineTransformTranslate(t, g->pivot.x + g->ride.x, g->pivot.y), own, own);
    return CGAffineTransformTranslate(t, -g->pivot.x, -g->pivot.y);
}
- (NSRect)rectOf:(HexAnnotElem *)e {
    CGRect r = CGRectMake(e->x.x, AC_INSET, e->w.x, AC_BTN_H);
    for (HexAnnotGroup *g in groups) if ([g->elems containsObject:e]) return CGRectApplyAffineTransform(r, [self poseOf:g]);
    return NSZeroRect;
}
// The one on show, else one still on its way out.
- (HexAnnotElem *)elem:(NSInteger)el {
    HexAnnotElem *old = nil;
    for (HexAnnotGroup *g in groups) for (HexAnnotElem *e in g->elems) if (e->el == el) { if (!g->leaving) return e; old = e; }
    return old;
}
- (BOOL)undoActiveAt:(uint64_t)nowMs {
    if (mode != AC_SENT || undoWindowMs == 0) return NO;
    return undoHeld ? undoHeldLeftMs > 0 : nowMs < undoUntilMs;
}

// ---- Layout: left group from the left wall, right group from the right, slack between them ----
- (CGFloat)put:(NSInteger)el x:(CGFloat)x w:(CGFloat)w label:(NSString *)label glyph:(int)glyph {
    HexAnnotElem *e = [[HexAnnotElem alloc] init];
    e->el = el;
    e->glyph = glyph;
    e->label = label;
    e->x = hg_at(x);
    e->w = hg_at(w);
    e->swap = hg_at(1.0);
    e->value = 1.0;
    [want addObject:e];
    return x + w + AC_INSET;
}
- (CGFloat)layRecording {
    NSString *t = ac_clock(elapsedMs);
    CGFloat digits = MAX(hg_text_w(@"0:00", HG_F_CLOCK), hg_text_w(t, HG_F_CLOCK)), bars = ac_meter_w();
    CGFloat dis = hg_text_w(@"Discard", HG_F_BODY) + 2.0 * AC_CHIP_PX, keep = hg_text_w(@"Keep", HG_F_BODY) + 2.0 * AC_CHIP_PX;
    CGFloat right = (confirmDiscard ? dis + AC_INSET + keep : 3.0 * AC_BTN_H + 2.0 * AC_INSET + AC_X_AIR) + AC_INSET;
    CGFloat W = ac_even(AC_CLOCK_X + digits + 11.0 + bars + 14.0 + right), x = W - right;
    [self put:AC_EL_CLOCK x:AC_CLOCK_X w:digits label:t glyph:0];
    [self put:AC_EL_METER x:AC_CLOCK_X + digits + 11.0 w:bars label:@"" glyph:0];
    if (confirmDiscard) {
        x = [self put:AC_HIT_DISCARD x:x w:dis label:@"Discard" glyph:0];
        [self put:AC_HIT_KEEP x:x w:keep label:@"Keep" glyph:0];
    } else {
        x = [self put:AC_HIT_PEN x:x w:AC_BTN_H label:@"" glyph:AC_G_PEN];
        x = [self put:AC_HIT_STOP x:x w:AC_BTN_H label:@"" glyph:0] + AC_X_AIR;
        [self put:AC_HIT_X x:x w:AC_BTN_H label:@"" glyph:AC_G_X];
    }
    return W;
}
- (BOOL)working { return mode == AC_PROCESSING || mode == AC_SENDING; }
- (CGFloat)layToast:(CGFloat)cap {
    if ([self working] && shell->metalRim && !stage.reduced) { // the light going round says it is working
        NSString *to = ac_lead(title);
        CGFloat said = MIN(ceil(ac_said_w(to, [title substringFromIndex:to.length])), cap - 2.0 * AC_WORDS_PX);
        CGFloat room = ac_even(said + 2.0 * AC_WORDS_PX);
        [self put:AC_EL_TITLE x:(room - said) * 0.5 w:said label:title glyph:0];
        return room;
    }
    BOOL always = mode == AC_SENT && alwaysState > 0, undo = mode == AC_SENT && undoWindowMs > 0;
    BOOL close = always || undo || mode == AC_ERROR;
    NSString *aLbl = alwaysState == 2 ? @"Always" : @"Always\u2026";
    CGFloat aw = hg_text_w(aLbl, HG_F_BODY) + 2.0 * AC_CHIP_PX + (alwaysState == 2 ? 15.0 : 0.0);
    CGFloat uw = 31.0 + hg_text_w(@"Undo", HG_F_BODY) + AC_CHIP_PX;
    CGFloat right = close ? (always ? aw + AC_INSET : 0.0) + (undo ? uw + AC_INSET : 0.0) + AC_BTN_H + AC_INSET : 0.0;
    CGFloat gap = !close ? 18.0 : (always || undo ? 14.0 : 8.0);
    NSString *lead = ac_lead(title);
    CGFloat tw = MAX(0.0, MIN(ceil(ac_said_w(lead, [title substringFromIndex:lead.length])), cap - AC_TEXT_X - gap - right));
    CGFloat rawW = AC_TEXT_X + tw + gap + right;
    if (mode == AC_SENT && alwaysOpen) rawW = MAX(rawW, MIN(AC_ALWAYS_MIN_W, cap));
    CGFloat W = ac_even(rawW), x = W - right;
    [self put:AC_EL_BADGE x:AC_R - 10.0 w:20.0 label:@"" glyph:mode == AC_SENT ? AC_G_DONE : mode == AC_ERROR ? AC_G_WARN : AC_G_SPIN];
    [self put:AC_EL_TITLE x:AC_TEXT_X w:tw label:title glyph:0];
    if (always) x = [self put:AC_HIT_ALWAYS_POST x:x w:aw label:aLbl glyph:alwaysState == 2 ? AC_G_CHECK : 0];
    if (undo) x = [self put:AC_HIT_UNDO x:x w:uw label:@"Undo" glyph:0];
    if (close) [self put:AC_HIT_DISMISS x:x w:AC_BTN_H label:@"" glyph:AC_G_X];
    return W;
}
- (CGFloat)laySaved:(CGFloat)cap {
    // The thumbnail already says it was saved. Beside it goes only what was said.
    NSString *said = thumbSlot && [title isEqualToString:@"Saved"] ? @"" : title;
    NSString *name = picker->all.count ? picker->all[0]->title : nil;
    CGFloat lead = thumbSlot ? AC_THUMB_X + AC_THUMB_W + 9.0 : 18.0;
    CGFloat cw = name ? AC_BTN_H : 32.0 + hg_text_w(@"Copy", HG_F_BODY) + AC_CHIP_PX;
    CGFloat sw = name ? AC_CHIP_PX + ceil(ac_said_w(@"Send to ", @"")) + MIN(hg_text_w(name, HG_F_STRONG), AC_NAME_MAX_W) + 11.0 : 0.0;
    CGFloat dw = !name && detail.length ? MIN(hg_text_w(detail, HG_F_SMALL), 180.0) : 0.0;
    CGFloat right = (dw > 0.0 ? dw + 12.0 : 0.0) + cw + AC_INSET + (name ? sw + AC_CHEVRON_W + AC_INSET : 0.0) + AC_BTN_H + AC_INSET;
    CGFloat gap = said.length ? 12.0 : 1.0;
    CGFloat tw = said.length ? MAX(24.0, MIN(hg_text_w(said, HG_F_LEAD), MIN(AC_SAID_MAX_W, cap - lead - gap - right))) : 0.0;
    CGFloat W = lead + tw + gap + right;
    if (dropOpen) W = MAX(W, MIN(AC_SHEET_W, cap));
    W = ac_even(W);
    CGFloat x = W - right;
    if (thumbSlot) [self put:AC_HIT_THUMB x:AC_THUMB_X w:AC_THUMB_W label:@"" glyph:0];
    if (said.length) [self put:AC_EL_TITLE x:lead w:MAX(tw, MIN(hg_text_w(said, HG_F_LEAD), x - gap - lead)) label:said glyph:0];
    if (dw > 0.0) x = [self put:AC_EL_DETAIL x:x w:dw label:detail glyph:0] + 6.0;
    x = [self put:AC_HIT_COPY x:x w:cw label:name ? @"" : @"Copy" glyph:copied ? AC_G_CHECK : AC_G_COPY];
    if (name) {
        x = [self put:AC_HIT_SEND x:x w:sw label:name glyph:0] - AC_INSET;
        x = [self put:AC_HIT_CHEVRON x:x w:AC_CHEVRON_W label:@"" glyph:AC_G_CHEVRON];
    }
    [self put:AC_HIT_DISMISS x:x w:AC_BTN_H label:@"" glyph:AC_G_X];
    return W;
}

// ---- What stays, what goes and what comes ----
- (HexAnnotGroup *)groupOf:(NSArray<HexAnnotElem *> *)es {
    HexAnnotGroup *g = [[HexAnnotGroup alloc] init];
    g->mode = mode;
    [g->elems addObjectsFromArray:es];
    double x0 = es.firstObject->x.to, x1 = x0;
    for (HexAnnotElem *e in es) { x0 = fmin(x0, e->x.to); x1 = fmax(x1, e->x.to + e->w.to); }
    g->pivot = CGPointMake((x0 + x1) * 0.5, AC_H * 0.5);
    [groups addObject:g];
    [shell->ink addSublayer:g->layer];
    return g;
}
- (void)drop:(HexAnnotGroup *)g {
    [g->layer removeFromSuperlayer];
    [groups removeObject:g];
}
// Leaves from where it stands, however far it had come. With Reduce Motion the glass jumps to its next size,
// so it goes at once rather than being cut by a wall.
- (void)dissolve:(HexAnnotGroup *)g {
    if (stage.reduced) { [self drop:g]; return; }
    if (g->leaving) return;
    if ([g settled]) g->span = hg_at(stage.w.x);
    g->leaving = YES;
    g->wait = g->a.to = 0.0;
    for (HexAnnotElem *e in g->elems) { e->x = hg_at(e->x.x); e->w = hg_at(e->w.x); e->hover.to = e->press.to = 0.0; }
}
// Changed its mind: what is still on its way out, and wanted again just as it was, turns around.
- (void)revive {
    for (HexAnnotGroup *g in groups) {
        if (!g->leaving || g->mode != mode) continue;
        NSUInteger n = 0;
        for (HexAnnotElem *e in g->elems) for (HexAnnotElem *w in want) {
            if (w->el == e->el && w->glyph == e->glyph && [w->label isEqualToString:e->label] && [self groupShowing:w->el] == nil) n++;
        }
        if (n < g->elems.count) continue;
        g->leaving = g->rides = NO;
        g->stale = YES;
        g->a.to = 1.0;
        g->ride.to = 0.0;
    }
}
- (HexAnnotGroup *)groupShowing:(NSInteger)el {
    for (HexAnnotGroup *g in groups) if (!g->leaving) for (HexAnnotElem *e in g->elems) if (e->el == el) return g;
    return nil;
}
// Whether `e` can become `n` where it is. A clock ticks, a glyph turns into a tick; new words are new content.
- (BOOL)turn:(HexAnnotElem *)e into:(HexAnnotElem *)n {
    BOOL ticks = e->el == AC_EL_CLOCK || e->el == AC_HIT_ALWAYS_POST;
    if (!ticks && ![e->label isEqualToString:n->label]) return NO;
    if (e->glyph != n->glyph) {
        if (e->el != AC_HIT_COPY && e->el != AC_HIT_ALWAYS_POST) return NO;
        e->oldGlyph = e->glyph;
        e->swap = hg_from(e->swap.x < 1.0 ? 1.0 - hg_unit(e->swap.x) : 0.0, 1.0);
    }
    e->glyph = n->glyph;
    e->label = n->label;
    e->x.to = n->x.x;
    e->w.to = n->w.x;
    return e->kept = YES;
}
// Takes `es` out of `g` and lets them go from exactly where and how they stand.
- (void)part:(NSArray<HexAnnotElem *> *)es from:(HexAnnotGroup *)g left:(BOOL)left width:(CGFloat)W {
    if (es.count == 0) return;
    HexAnnotGroup *o = g;
    if (es.count < g->elems.count) {
        [g->elems removeObjectsInArray:es];
        o = [self groupOf:es];
        o->a = g->a;
        o->ride = g->ride;
        if (![g settled]) { o->whole = g->whole; o->span = g->span; o->pivot = g->pivot; }
    }
    [self dissolve:o];
    if (left && !o->whole) { o->rides = YES; o->ride.v = -0.5 * stage.w.v; o->ride.to = o->ride.x - 0.5 * (W - stage.w.x); }
}
- (void)place:(CGFloat)W animate:(BOOL)anim entering:(BOOL)entering {
    double wait = stage.reduced ? 0.0 : AC_WAIT;
    HexAnnotGroup *unseen = nil; // laid out, but still waiting to appear: nobody will miss it
    for (HexAnnotElem *n in want) n->x = hg_at(n->x.x - W * 0.5);
    for (HexAnnotGroup *g in [groups copy]) {
        if (g->rides) g->ride.to -= 0.5 * (W - stage.w.to);
        if (!g->leaving && g->whole && g->a.x == 0.0) unseen = g;
        if (!anim) [self drop:g];
    }
    if (!anim || unseen || laidMode != mode) {
        if (unseen) { wait = fmin(wait, fmax(0.0, unseen->wait)); [self drop:unseen]; }
        for (HexAnnotGroup *g in [groups copy]) [self dissolve:g];
        HexAnnotGroup *g = [self groupOf:want];
        g->whole = YES;
        g->span = hg_at(W);
        g->pivot = CGPointMake(0.0, AC_H * 0.5);
        if (!anim && (!entering || stage.reduced)) return; // it comes with the glass
        g->a = hg_from(0.0, 1.0);
        g->wait = wait;
        for (HexAnnotElem *n in want) if (n->glyph == AC_G_DONE) n->swap = hg_from(0.0, 1.0);
        return;
    }
    [self revive];
    NSMutableArray<HexAnnotElem *> *fresh = [NSMutableArray array];
    for (HexAnnotGroup *g in groups) for (HexAnnotElem *e in g->elems) e->kept = NO;
    BOOL sends = NO;
    for (HexAnnotElem *n in want) {
        HexAnnotElem *e = [self groupShowing:n->el] ? [self elem:n->el] : nil;
        // Send and its chevron are halves of one button, so they come and go together.
        if (!e || (n->el == AC_HIT_CHEVRON && sends) || ![self turn:e into:n]) { [fresh addObject:n]; sends |= n->el == AC_HIT_SEND; }
    }
    BOOL gone = NO;
    for (HexAnnotGroup *g in [groups copy]) {
        if (g->leaving) continue;
        g->stale = YES;
        g->span.to = W;
        NSMutableArray<HexAnnotElem *> *left = [NSMutableArray array], *right = [NSMutableArray array];
        for (HexAnnotElem *e in g->elems) if (!e->kept) [ac_from_left(e->el) ? left : right addObject:e];
        gone |= left.count + right.count > 0;
        [self part:left from:g left:YES width:W];
        [self part:right from:g left:NO width:W];
    }
    if (fresh.count == 0) return;
    for (HexAnnotElem *n in fresh) { // from the wall it belongs to, wherever that has got to
        double side = ac_from_left(n->el) ? -0.5 : 0.5;
        n->x.x += side * (stage.w.x - W);
        n->x.v = side * stage.w.v;
    }
    HexAnnotGroup *g = [self groupOf:fresh];
    g->a = hg_from(0.0, 1.0);
    g->wait = gone ? wait : 0.0;
}
- (void)fitSheet {
    if (dropOpen) {
        sheetIsAlways = NO;
        sheetW = stage.w.to;
        [picker layoutForWidth:sheetW];
        sheet->stale = YES;
    } else if (alwaysOpen) {
        sheetIsAlways = YES;
        sheetW = stage.w.to;
        alwaysPop->alwaysState = alwaysState;
        [alwaysPop layoutForWidth:sheetW];
        sheet->stale = YES;
    }
    stage.h.to = dropOpen ? AC_H + picker->cachedH : (alwaysOpen ? AC_H + alwaysPop->cachedH : AC_H);
}
- (CGFloat)layoutWithMaxWidth:(CGFloat)maxW animate:(BOOL)anim {
    [want removeAllObjects];
    CGFloat W = mode == AC_REC     ? [self layRecording]
                : mode == AC_SAVED ? [self laySaved:MIN(AC_SAVED_MAX_W, maxW)]
                                   : [self layToast:MIN(AC_TOAST_MAX_W, maxW)];
    BOOL entering = !anim && stage.alpha.x <= 0.0;
    if (entering) rim = hex_rim_at_rest([self rimAim].sanguine);
    if (entering && mode == AC_REC && !stage.reduced) hex_rim_launch(&rim);
    if (mode == AC_SENT && laidMode != AC_SENT) hex_rim_sent(&rim);
    [self place:W animate:anim entering:entering];
    laidMode = mode;
    dropMax = maxW;
    if (anim) stage.w.to = W;
    else stage.w = entering && !stage.reduced ? hg_from(ac_seed(W), W) : hg_at(W);
    [self fitSheet];
    if (!anim) { stage.h = hg_at(stage.h.to); sheet->a = sheetIsAlways ? alwaysPop->open : picker->open; }
    [self sync];
    return W;
}

// ---- Motion ----
- (BOOL)step:(HexAnnotGroup *)g by:(double)dt {
    BOOL still = stage.reduced, moved = NO;
    hg_step(&g->span, AC_C_SHELL, dt, 0.04);
    BOOL rode = hg_step(&g->ride, AC_C_SHELL, dt, 0.04);
    for (HexAnnotElem *e in g->elems) {
        if (still) { moved |= e->x.x != e->x.to || e->w.x != e->w.to; e->x = hg_at(e->x.to); e->w = hg_at(e->w.to); }
        moved |= hg_step(&e->x, AC_C_SHELL, dt, 0.04);
        moved |= hg_step(&e->w, AC_C_SHELL, dt, 0.04);
        moved |= hg_step_two(&e->hover, HG_C_HOVER_IN, HG_C_HOVER_OUT, dt, 0.004);
        moved |= hg_step_two(&e->press, HG_C_DOWN, HG_C_UP, dt, 0.004);
        if (g->wait <= 0.0) moved |= hg_step(&e->swap, e->glyph == AC_G_DONE && !still ? AC_C_POP : AC_C_SWAP, dt, 0.004);
        if (e->swap.x == 1.0 && e->swap.v == 0.0) e->oldGlyph = 0;
        if (e->el == AC_HIT_UNDO && !g->leaving && undoWindowMs > 0) {
            double was = e->value;
            e->value = hg_unit((undoHeld ? (double)undoHeldLeftMs : (double)undoUntilMs - clock * 1000.0) / (double)undoWindowMs);
            g->stale |= e->value != was;
        }
    }
    g->stale |= moved;
    if (g->wait > 0.0) { g->wait -= dt; return YES; }
    return hg_step_two(&g->a, still ? AC_C_REDUCED : AC_C_IN, still ? AC_C_REDUCED : AC_C_OUT, dt, 0.004) || moved || rode;
}
- (HexRimAim)rimAim {
    BOOL live = mode == AC_REC && recLive && !stage.leaving;
    return (HexRimAim){
        .level = live ? hg_unit(meter.voice.level) : 0.0,
        .sanguine = mode == AC_REC || [self working] || (stage.leaving && !stage.reduced),
        .orbit = [self working] && !stage.leaving,
        .breathe = live ? 1.0f : 0.0f,
        .still = stage.reduced,
    };
}
- (int)stepTo:(double)nowSec {
    // A stalled main thread resumes the motion where it stopped instead of jumping to the end.
    double dt = lastStep > 0.0 ? fmin(fmax(nowSec - lastStep, 0.0), 0.05) : 1.0 / 120.0;
    lastStep = clock = nowSec;
    double turn = picker->turn.x, tick = picker->tick.x, aopen = alwaysPop->open.x;
    BOOL still = stage.reduced, mv = ac_stage_step(&stage, dt), bars = NO;
    BOOL listed = [picker stepBy:dt reduced:still];
    listed = [alwaysPop stepBy:dt reduced:still] || listed;
    BOOL art = ac_pen_step(&pen, dt, still);
    art |= hg_step(&thumbIn, AC_C_SWAP, dt, 0.004);
    art |= picker->turn.x != turn || alwaysPop->open.x != aopen;
    HexAnnotGroup *home = nil; // where controls that have arrived settle in with the rest
    for (HexAnnotGroup *g in [groups copy]) {
        if (art && !g->leaving) g->stale = YES;
        mv |= [self step:g by:dt];
        if (g->leaving && g->a.x == 0.0) [self drop:g];
        else if (g->whole && [g settled]) home = g;
    }
    for (HexAnnotGroup *g in [groups copy]) {
        if (!home || g->whole || ![g settled] || g->ride.x != 0.0) continue;
        [home->elems addObjectsFromArray:g->elems];
        home->stale = YES;
        [self drop:g];
    }
    sheet->a = sheetIsAlways ? alwaysPop->open : picker->open;
    sheet->stale |= picker->tick.x != tick;
    mv |= art || listed;
    int need = AC_FRAMES_NONE;
    if (mode == AC_REC && recLive) {
        bars = hg_meter_step(&meter, dt);
        need = bars ? AC_FRAMES_METER : still ? AC_FRAMES_NONE : AC_FRAMES_LOOP;
        HexAnnotGroup *g = need ? [self groupShowing:AC_EL_METER] : nil;
        if (g) g->stale = YES;
    } else if (!undoHeld && [self undoActiveAt:(uint64_t)(nowSec * 1000.0)]) {
        need = AC_FRAMES_LOOP;
    }
    if (shell->metalRim) {
        int light = hex_rim_step(&rim, [self rimAim], dt);
        need = MAX(need, light == HEX_RIM_MOVES ? AC_FRAMES_METER : light == HEX_RIM_BREATHES ? AC_FRAMES_LOOP : AC_FRAMES_NONE);
    }
    if (mv) need = AC_FRAMES_SPRING;
    if (need == AC_FRAMES_NONE) lastStep = 0.0;
    [self sync];
    return need;
}

// ---- Layers ----
- (CGRect)areaOf:(HexAnnotGroup *)g {
    if (g == sheet) return CGRectMake(-sheetW * 0.5, AC_H, sheetW, g->tall);
    CGRect u = CGRectNull;
    for (HexAnnotElem *e in g->elems) u = CGRectUnion(u, CGRectMake(e->x.x, AC_INSET, e->w.x, AC_BTN_H));
    return CGRectInset(u, -24.0, -AC_INSET);
}
- (void)draw:(HexAnnotGroup *)g {
    if (g == sheet) g->tall = [self sheetTall];
    g->art = ac_art([self areaOf:g], dpp, ^(CGContextRef ctx) { [self paint:g ctx:ctx]; });
    g->stale = NO;
}
- (void)show:(HexAnnotGroup *)g in:(NSRect)s {
    double q = hg_unit(g->a.x), sigma = stage.reduced ? 0.0 : ac_look_blur(q);
    CALayer *l = g->layer;
    if (q <= 0.0) { l.opacity = 0.0f; l.contents = nil; g->art = (AcArt){ 0 }; g->stale = YES; return; }
    BOOL drawn = NO;
    if (![self frozen:g]) {
        if (g == sheet) g->stale |= [self sheetTall] != g->tall;
        else if (q < 1.0) for (HexAnnotElem *e in g->elems) g->stale |= e->glyph == AC_G_SPIN;
        if (g->stale) { [self draw:g]; drawn = YES; }
    }
    if (drawn || fabs(sigma - g->sigma) > 0.12 || (sigma == 0.0 && g->sigma > 0.0)) {
        CGRect area = CGRectZero;
        l.contents = (__bridge_transfer id)ac_soften(&g->art, sigma, &area);
        l.bounds = CGRectMake(0.0, 0.0, area.size.width, area.size.height);
        g->area = area;
        g->sigma = sigma;
    }
    CGAffineTransform t = [self poseOf:g];
    CGPoint mid = CGPointApplyAffineTransform(CGPointMake(CGRectGetMidX(g->area), CGRectGetMidY(g->area)), t);
    l.position = CGPointMake(mid.x - NSMinX(s), mid.y - NSMinY(s));
    l.affineTransform = CGAffineTransformMakeScale(t.a, t.d);
    l.opacity = (float)(stage.reduced ? q : ac_look_alpha(q));
    [self turnArc:g];
}
- (void)turnArc:(HexAnnotGroup *)g {
    HexAnnotElem *at = nil;
    for (HexAnnotElem *e in g->elems) if (e->glyph == AC_G_SPIN) at = e;
    double a = at ? ac_arc_show(g->a.x) : 0.0;
    if (a <= 0.0) { g->arc.hidden = YES; return; }
    if (!g->arc) { g->arc = ac_arc_layer(dpp); [g->layer addSublayer:g->arc]; }
    g->arc.hidden = NO;
    g->arc.opacity = (float)a;
    g->arc.position = CGPointMake(at->x.x + at->w.x * 0.5 - g->area.origin.x, AC_H * 0.5 - g->area.origin.y);
}
// Puts the glass and everything on it where the springs are.
- (void)sync {
    [CATransaction setDisableActions:YES]; // for the whole turn, so the glass's own layout lands with it
    NSRect s = [self shellRect];
    shell->light = hex_rim_state(&rim);
    shell->bead = stage.round.x;
    [shell moveTo:s scale:stage.scale.x alpha:hg_unit(stage.alpha.x) dpp:dpp];
    [self show:sheet in:s];
    for (HexAnnotGroup *g in groups) [self show:g in:s];
}
- (void)redrawList {
    sheet->stale = YES;
    [self sync];
}
// The island is leaving: what it shows goes first. Shown again on the way, it starts over with new content.
- (void)clear {
    if (!stage.reduced) {
        for (HexAnnotGroup *g in groups) [self dissolve:g];
        hex_rim_ember(&rim);
    }
    laidMode = -1;
}

// ---- Hit testing: exactly the pixels on screen this frame ----
- (NSView *)hitTest:(NSPoint)p {
    return [self hitAt:self.superview ? [self convertPoint:p fromView:self.superview] : p] == AC_HIT_NONE ? nil : self;
}
- (NSInteger)hitAt:(NSPoint)p {
    NSRect s = [self shellRect];
    if (stage.alpha.x < 0.5 || !ac_in_round(p, s, shell->radius)) return AC_HIT_NONE;
    if (p.y < NSMinY(s) + AC_H * stage.scale.x) {
        for (HexAnnotGroup *g in groups) {
            // Not yet clickable while it dissolves in, so a double-click can't land on what replaced it.
            if (g->leaving || g->a.x < 0.5) continue;
            CGPoint q = CGPointApplyAffineTransform(p, CGAffineTransformInvert([self poseOf:g]));
            double end = 1e9;
            for (HexAnnotElem *e in g->elems) end = fmin(end, stage.w.x * 0.5 - e->x.x - e->w.x);
            for (HexAnnotElem *e in g->elems) {
                if (e->el >= AC_HIT_PILL_BG) continue;
                // Controls take the glass's inset too: half of each gap between them, and all of it at the end.
                CGFloat x0 = e->x.x - (e->el == AC_HIT_CHEVRON ? 0.0 : AC_INSET * 0.5), x1 = e->x.x + e->w.x + (e->el == AC_HIT_SEND ? 0.0 : AC_INSET * 0.5);
                if (stage.w.x * 0.5 - e->x.x - e->w.x <= end + 0.5) x1 = 1e9;
                if (q.x >= x0 && q.x < x1) return e->el;
            }
        }
        return AC_HIT_PILL_BG;
    }
    BOOL openNow = sheetIsAlways ? (alwaysOpen && alwaysPop->open.x >= 0.5) : (dropOpen && picker->open.x >= 0.5);
    if (!openNow) return AC_HIT_DROP_BG;
    CGPoint q = CGPointApplyAffineTransform(p, CGAffineTransformInvert([self poseOf:sheet]));
    NSPoint lp = NSMakePoint(q.x + sheetW * 0.5, q.y - AC_H);
    CGFloat sh = [self sheetTall];
    return sheetIsAlways ? [alwaysPop hitLocal:lp height:sh] : [picker hitLocal:lp height:sh];
}
- (void)hoverAt:(NSPoint)p over:(BOOL)over {
    NSInteger h = over ? [self hitAt:p] : AC_HIT_NONE;
    NSInteger vis = (h == AC_HIT_PILL_BG || h == AC_HIT_DROP_BG || h == AC_HIT_SEARCH) ? AC_HIT_NONE : h;
    NSInteger row = vis - AC_HIT_ROW;
    BOOL changed = vis != hover;
    if (changed && row >= 0 && row < (NSInteger)picker->filtered.count) picker->selected = row;
    if (changed) {
        hover = vis;
        sheet->stale = YES;
    }
    for (HexAnnotGroup *g in groups) for (HexAnnotElem *e in g->elems) e->hover.to = !g->leaving && e->el == vis ? 1.0 : 0.0;
    [self.host capsulePointer:h != AC_HIT_NONE];
    if (changed) [self.host capsuleNeedsFrames];
}
- (void)press:(NSInteger)hit {
    pressed = hit;
    sheet->stale = YES;
    for (HexAnnotGroup *g in groups) for (HexAnnotElem *e in g->elems) e->press.to = !g->leaving && hit != AC_HIT_NONE && e->el == hit ? 1.0 : 0.0;
    [self.host capsuleNeedsFrames];
}
- (NSPoint)local:(NSEvent *)e { return [self convertPoint:e.locationInWindow fromView:nil]; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (track) [self removeTrackingArea:track];
    track = [[NSTrackingArea alloc] initWithRect:NSZeroRect
                                         options:(NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect)
                                           owner:self userInfo:nil];
    [self addTrackingArea:track];
}
- (void)mouseMoved:(NSEvent *)e { [self hoverAt:[self local:e] over:YES]; }
- (void)mouseEntered:(NSEvent *)e { [self hoverAt:[self local:e] over:YES]; }
- (void)mouseExited:(NSEvent *)e { (void)e; [self hoverAt:NSZeroPoint over:NO]; }
- (void)mouseDown:(NSEvent *)e {
    NSInteger h = [self hitAt:[self local:e]];
    if (h == AC_HIT_PILL_BG) { [self.window performWindowDragWithEvent:e]; return; }
    if (h == AC_HIT_NONE || h == AC_HIT_DROP_BG || h == AC_HIT_SEARCH) return;
    [self press:h];
}
- (void)mouseDragged:(NSEvent *)e { [self hoverAt:[self local:e] over:YES]; }
- (void)mouseUp:(NSEvent *)e {
    NSInteger was = pressed, h = [self hitAt:[self local:e]];
    [self press:AC_HIT_NONE];
    if (was != AC_HIT_NONE && h == was) [self.host capsuleHit:was shift:(e.modifierFlags & NSEventModifierFlagShift) != 0];
}
- (void)scrollWheel:(NSEvent *)e {
    NSInteger most = (NSInteger)picker->filtered.count - AC_MAX_VISIBLE_ROWS;
    if (!dropOpen || most <= 0) return;
    if (e.phase == NSEventPhaseBegan) scrollBy = 0.0;
    // A trackpad moves the list one row per row of travel; a wheel, one per notch.
    scrollBy += e.hasPreciseScrollingDeltas ? e.scrollingDeltaY / AC_ROW_H : (e.scrollingDeltaY > 0.0 ? 1.0 : (e.scrollingDeltaY < 0.0 ? -1.0 : 0.0));
    NSInteger rows = (NSInteger)trunc(scrollBy);
    if (rows == 0) return;
    scrollBy -= (CGFloat)rows;
    NSInteger next = MAX(0, MIN(most, picker->scrollTop - rows));
    if (next == picker->scrollTop) { scrollBy = 0.0; return; }
    picker->scrollTop = next;
    [self fitSheet];
    [self.host capsuleNeedsFrames];
}

@end

#import "annot_capsule_paint.h"

#endif
