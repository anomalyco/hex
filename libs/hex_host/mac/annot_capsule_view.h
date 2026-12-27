// The Annotate island (annot_overlay_mac.m): one piece of glass for recording, processing, saved, sending,
// sent and error, which opens downward into the "Send to" list.
//   - The glass springs, the content dissolves. All a state shows is one group, drawn onto one plate that
//     blurs, shrinks and fades toward the island's middle. It never moves up or down, and is always small
//     enough to fit between walls that are still on their way.
//   - Inside a state only what changes dissolves. The rest rides the walls and stays sharp.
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
enum { AC_EL_ORB = 60, AC_EL_CLOCK, AC_EL_METER, AC_EL_BADGE, AC_EL_TITLE, AC_EL_DETAIL };
// How fast frames are still needed: not at all, for a slow loop such as the Undo ring, for the meter, for springs.
enum { AC_FRAMES_NONE = 0, AC_FRAMES_LOOP = 1, AC_FRAMES_METER = 2, AC_FRAMES_SPRING = 3 };

static const CGFloat AC_SAVED_MAX_W = 560.0, AC_TOAST_MAX_W = 520.0;
static const CGFloat AC_NAME_MAX_W = 190.0, AC_SAID_MAX_W = 148.0; // a session's name, and what was said
static const CGFloat AC_THUMB_W = 50.0, AC_THUMB_R = 8.0, AC_CHIP_PX = 14.0, AC_CHEVRON_W = 30.0, AC_TEXT_X = 40.0;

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
    CGPoint pivot;                // what it shrinks toward
    CALayer *layer, *arc;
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
- (int)stepTo:(double)nowSec;
- (void)sync;
- (NSRect)shellRect;
- (NSRect)rectOf:(HexAnnotElem *)e;
- (HexAnnotElem *)elem:(NSInteger)el;
- (NSInteger)hitAt:(NSPoint)p;
- (void)hoverAt:(NSPoint)p over:(BOOL)over;
- (void)redrawList;
- (void)clear;
- (BOOL)undoActiveAt:(uint64_t)nowMs;
@end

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
// How much a group has to shrink to fit between the walls as they are.
- (CGFloat)sheetH { return sheetIsAlways ? alwaysPop->cachedH : picker->cachedH; }
- (double)fitOf:(HexAnnotGroup *)g {
    if ([g settled]) return 1.0;
    if (g == sheet) return hg_unit(fmin((stage.h.x - AC_H) / fmax(1.0, [self sheetH]), stage.w.x / fmax(1.0, sheetW)));
    return g->whole && g->span.x > 1.0 ? hg_unit(stage.w.x / g->span.x) : 1.0;
}
// From a group's own space, measured from the island's middle and top edge, to this view's.
- (CGAffineTransform)poseOf:(HexAnnotGroup *)g {
    NSRect s = [self shellRect];
    double k = stage.scale.x, own = stage.reduced ? 1.0 : fmax(0.05, fmin(ac_look_scale(g->a.x), [self fitOf:g]));
    CGAffineTransform t = CGAffineTransformMake(k, 0.0, 0.0, k, NSMidX(s), NSMinY(s));
    t = CGAffineTransformScale(CGAffineTransformTranslate(t, g->pivot.x, g->pivot.y), own, own);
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
    CGFloat right = (confirmDiscard ? dis + AC_INSET + keep : 3.0 * AC_BTN_H + 2.0 * AC_INSET) + AC_INSET;
    CGFloat W = ac_even(AC_TEXT_X + digits + 11.0 + bars + 14.0 + right), x = W - right;
    [self put:AC_EL_ORB x:AC_R - 8.0 w:16.0 label:@"" glyph:0];
    [self put:AC_EL_CLOCK x:AC_TEXT_X w:digits label:t glyph:0];
    [self put:AC_EL_METER x:AC_TEXT_X + digits + 11.0 w:bars label:@"" glyph:0];
    if (confirmDiscard) {
        x = [self put:AC_HIT_DISCARD x:x w:dis label:@"Discard" glyph:0];
        [self put:AC_HIT_KEEP x:x w:keep label:@"Keep" glyph:0];
    } else {
        x = [self put:AC_HIT_PEN x:x w:AC_BTN_H label:@"" glyph:AC_G_PEN];
        x = [self put:AC_HIT_STOP x:x w:AC_BTN_H label:@"" glyph:0];
        [self put:AC_HIT_X x:x w:AC_BTN_H label:@"" glyph:AC_G_X];
    }
    return W;
}
- (CGFloat)layToast:(CGFloat)cap {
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
    CGFloat lead = thumbSlot ? AC_INSET + AC_THUMB_W + 11.0 : 18.0;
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
    if (thumbSlot) [self put:AC_HIT_THUMB x:AC_INSET w:AC_THUMB_W label:@"" glyph:0];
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
        g->leaving = NO;
        g->a.to = 1.0;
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
- (void)place:(CGFloat)W animate:(BOOL)anim entering:(BOOL)entering {
    for (HexAnnotElem *n in want) n->x = hg_at(n->x.x - W * 0.5);
    if (!anim) for (HexAnnotGroup *g in [groups copy]) [self drop:g];
    if (!anim || laidMode != mode) {
        for (HexAnnotGroup *g in [groups copy]) [self dissolve:g];
        HexAnnotGroup *g = [self groupOf:want];
        g->whole = YES;
        g->span = hg_at(W);
        g->pivot = CGPointMake(0.0, AC_H * 0.5);
        if (!anim && (!entering || stage.reduced)) return; // it comes with the glass
        g->a = hg_from(0.0, 1.0);
        g->wait = stage.reduced ? 0.0 : AC_WAIT;
        for (HexAnnotElem *n in want) if (n->glyph == AC_G_DONE) n->swap = hg_from(0.0, 1.0);
        return;
    }
    [self revive];
    NSMutableArray<HexAnnotElem *> *fresh = [NSMutableArray array];
    for (HexAnnotGroup *g in groups) for (HexAnnotElem *e in g->elems) e->kept = NO;
    for (HexAnnotElem *n in want) {
        HexAnnotElem *e = [self groupShowing:n->el] ? [self elem:n->el] : nil;
        if (!e || ![self turn:e into:n]) [fresh addObject:n];
    }
    BOOL gone = NO;
    for (HexAnnotGroup *g in [groups copy]) {
        if (g->leaving) continue;
        g->stale = YES;
        g->span.to = W;
        NSMutableArray<HexAnnotElem *> *out = [NSMutableArray array];
        for (HexAnnotElem *e in g->elems) if (!e->kept) [out addObject:e];
        if (out.count == 0) continue;
        gone = YES;
        if (out.count == g->elems.count) { [self dissolve:g]; continue; }
        [g->elems removeObjectsInArray:out];
        HexAnnotGroup *o = [self groupOf:out];
        o->a = g->a;
        [self dissolve:o];
    }
    if (fresh.count == 0) return;
    for (HexAnnotElem *n in fresh) { // from the wall it belongs to, wherever that has got to
        double side = n->el == AC_HIT_THUMB || (n->el >= AC_EL_ORB && n->el <= AC_EL_TITLE) ? -0.5 : 0.5;
        n->x.x += side * (stage.w.x - W);
        n->x.v = side * stage.w.v;
    }
    HexAnnotGroup *g = [self groupOf:fresh];
    g->a = hg_from(0.0, 1.0);
    g->wait = gone && !stage.reduced ? AC_WAIT : 0.0;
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
    [self place:W animate:anim entering:entering];
    laidMode = mode;
    dropMax = maxW;
    if (anim) stage.w.to = W;
    else stage.w = entering && !stage.reduced ? hg_from(W * AC_SEED, W) : hg_at(W);
    [self fitSheet];
    if (!anim) { stage.h = hg_at(stage.h.to); sheet->a = sheetIsAlways ? alwaysPop->open : picker->open; }
    [self sync];
    return W;
}

// ---- Motion ----
- (BOOL)step:(HexAnnotGroup *)g by:(double)dt {
    BOOL still = stage.reduced, moved = NO;
    hg_step(&g->span, AC_C_SHELL, dt, 0.04);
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
    return hg_step_two(&g->a, still ? AC_C_REDUCED : AC_C_IN, still ? AC_C_REDUCED : AC_C_OUT, dt, 0.004) || moved;
}
- (int)stepTo:(double)nowSec {
    // A stalled main thread resumes the motion where it stopped instead of jumping to the end.
    double dt = lastStep > 0.0 ? fmin(fmax(nowSec - lastStep, 0.0), 0.05) : 1.0 / 120.0;
    lastStep = clock = nowSec;
    double tall = stage.h.x, turn = picker->turn.x, tick = picker->tick.x, aopen = alwaysPop->open.x;
    BOOL still = stage.reduced, mv = ac_stage_step(&stage, dt), bars = NO;
    BOOL listed = [picker stepBy:dt reduced:still];
    listed = [alwaysPop stepBy:dt reduced:still] || listed;
    BOOL grown = stage.h.x != tall, art = ac_pen_step(&pen, dt, still);
    art |= hg_step(&thumbIn, AC_C_SWAP, dt, 0.004);
    art |= grown || picker->turn.x != turn || alwaysPop->open.x != aopen;
    HexAnnotGroup *home = nil; // where controls that have arrived settle in with the rest
    for (HexAnnotGroup *g in [groups copy]) {
        if (art && !g->leaving) g->stale = YES;
        mv |= [self step:g by:dt];
        if (g->leaving && g->a.x == 0.0) [self drop:g];
        else if (g->whole && [g settled]) home = g;
    }
    for (HexAnnotGroup *g in [groups copy]) {
        if (!home || g->whole || ![g settled]) continue;
        [home->elems addObjectsFromArray:g->elems];
        home->stale = YES;
        [self drop:g];
    }
    sheet->a = sheetIsAlways ? alwaysPop->open : picker->open;
    sheet->stale |= grown || picker->tick.x != tick;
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
    if (mv) need = AC_FRAMES_SPRING;
    if (need == AC_FRAMES_NONE) lastStep = 0.0;
    [self sync];
    return need;
}

// ---- Layers ----
- (CGRect)areaOf:(HexAnnotGroup *)g soft:(double)sigma {
    CGFloat pad = ceil(sigma * 2.6);
    if (g == sheet) return CGRectInset(CGRectMake(-sheetW * 0.5, AC_H, sheetW, [g settled] ? stage.h.x - AC_H : [self sheetH]), -pad, -pad);
    CGRect u = CGRectNull;
    for (HexAnnotElem *e in g->elems) u = CGRectUnion(u, CGRectMake(e->x.x, AC_INSET, e->w.x, AC_BTN_H));
    u = CGRectInset(u, -24.0 - pad, -AC_INSET - pad);
    return pad > 0.0 ? u : CGRectIntersection(u, CGRectMake(-stage.w.x * 0.5, 0.0, stage.w.x, AC_H));
}
- (void)show:(HexAnnotGroup *)g in:(NSRect)s {
    double q = hg_unit(g->a.x), sigma = stage.reduced ? 0.0 : ac_look_blur(q);
    CALayer *l = g->layer;
    if (q <= 0.0) { l.opacity = 0.0f; l.contents = nil; g->stale = YES; return; }
    if (g->stale || fabs(sigma - g->sigma) > 0.12 || (sigma == 0.0 && g->sigma > 0.0)) {
        CGRect area = [self areaOf:g soft:sigma];
        l.contents = (__bridge_transfer id)ac_plate(&area, dpp, sigma, ^(CGContextRef ctx) { [self paint:g ctx:ctx]; });
        l.bounds = CGRectMake(0.0, 0.0, area.size.width, area.size.height);
        g->area = area;
        g->sigma = sigma;
        g->stale = NO;
    }
    CGAffineTransform t = [self poseOf:g];
    CGPoint mid = CGPointApplyAffineTransform(CGPointMake(CGRectGetMidX(g->area), CGRectGetMidY(g->area)), t);
    l.position = CGPointMake(mid.x - NSMinX(s), mid.y - NSMinY(s));
    l.affineTransform = CGAffineTransformMakeScale(t.a, t.d);
    l.opacity = (float)(stage.reduced ? q : ac_look_alpha(q));
    [self turnArc:g];
}
// Core Animation turns the spinner once it is sharp enough to tell. Until then it is drawn with the rest.
static double ac_arc_show(double q) { return hg_unit((q - 0.55) / 0.40); }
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
    if (!stage.reduced) for (HexAnnotGroup *g in groups) [self dissolve:g];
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
    CGFloat sh = [sheet settled] ? stage.h.x - AC_H : [self sheetH];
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

// ---- Drawing, from the island's middle and top edge ----
- (void)paint:(HexAnnotGroup *)g ctx:(CGContextRef)ctx {
    hg_screen_dpp = dpp;
    if (g == sheet) {
        CGContextTranslateCTM(ctx, -sheetW * 0.5, AC_H);
        CGFloat sh = [g settled] ? stage.h.x - AC_H : [self sheetH];
        if (sheetIsAlways) ac_draw_always_popover(ctx, alwaysPop, sheetW, sh, hover, pressed);
        else ac_draw_picker(ctx, picker, sheetW, sh, hover, pressed, clock);
        return;
    }
    for (HexAnnotElem *e in g->elems) {
        CGRect r = CGRectMake(e->x.x, AC_INSET, e->w.x, AC_BTN_H);
        CGContextSaveGState(ctx);
        if (e->el == AC_HIT_SEND) {
            for (HexAnnotElem *c in g->elems) if (c->el == AC_HIT_CHEVRON) { [self paintSend:e chevron:c ctx:ctx rect:r]; break; }
        } else {
            [self sink:e->el == AC_HIT_PEN ? ac_pen_scale(&pen) - 0.05 * e->press.x : 1.0 - 0.06 * e->press.x about:r ctx:ctx];
            [self paint:e of:g ctx:ctx rect:r];
        }
        CGContextRestoreGState(ctx);
    }
}
- (void)sink:(CGFloat)k about:(CGRect)r ctx:(CGContextRef)ctx {
    if (stage.reduced || fabs(k - 1.0) < 1e-4) return;
    CGContextTranslateCTM(ctx, CGRectGetMidX(r), CGRectGetMidY(r));
    CGContextScaleCTM(ctx, k, k);
    CGContextTranslateCTM(ctx, -CGRectGetMidX(r), -CGRectGetMidY(r));
}
// One button with two halves: the body sends, the chevron opens the list. The one solid thing on the island.
- (void)paintSend:(HexAnnotElem *)e chevron:(HexAnnotElem *)c ctx:(CGContextRef)ctx rect:(CGRect)r {
    CGFloat cy = CGRectGetMidY(r), seam = CGRectGetMaxX(r), open = 0.6 * hg_unit(picker->turn.x);
    CGRect all = CGRectMake(r.origin.x, r.origin.y, r.size.width + c->w.x, r.size.height);
    HgTouch body = { hg_unit(e->hover.x), hg_unit(e->press.x), 0.0 }, more = { fmax(hg_unit(c->hover.x), open), hg_unit(c->press.x), 0.0 };
    [self sink:1.0 - 0.03 * fmax(e->press.x, c->press.x) about:all ctx:ctx];
    for (int half = 0; half < 2; half++) {
        CGContextSaveGState(ctx);
        CGContextClipToRect(ctx, half ? CGRectMake(ac_snap(seam), r.origin.y, c->w.x + 1.0, r.size.height) : CGRectMake(r.origin.x, r.origin.y, ac_snap(seam) - r.origin.x, r.size.height));
        hg_draw_control(ctx, all, AC_CHIP_R, HG_SOLID, half ? more : body, YES);
        CGContextRestoreGState(ctx);
    }
    hg_seam(ctx, seam, cy, 16.0, hg_black(0.18));
    CGFloat x = r.origin.x + AC_CHIP_PX, lead = hg_line_w(hg_line(@"Send to ", HG_F_LEAD));
    hg_text(ctx, @"Send to ", HG_F_LEAD, x, cy, 90.0, -1, hg_rgba(0x101014, 0.62));
    hg_text(ctx, e->label, HG_F_STRONG, x + lead, cy, seam - 10.0 - x - lead, -1, hg_control_ink(HG_SOLID, body, NO, YES));
    CGContextTranslateCTM(ctx, seam + c->w.x * 0.5 - 1.0, cy);
    CGContextRotateCTM(ctx, M_PI * picker->turn.x);
    ac_icon(ctx, AC_G_CHEVRON, 0.0, 0.0, 10.5, NSFontWeightSemibold, hg_rgba(0x101014, 0.70 + 0.25 * more.hover));
}
- (void)paintThumb:(CGRect)r hover:(CGFloat)hov ctx:(CGContextRef)ctx {
    CGContextSaveGState(ctx);
    CGFloat rest = AC_THUMB_R, foot = rest + (AC_CHIP_R - rest) * hg_unit(1.0 - (stage.h.x - AC_H) / 60.0);
    CGContextBeginPath(ctx);
    ac_add_nested(ctx, r, rest, AC_CHIP_R, foot);
    CGContextClip(ctx);
    hg_fill(ctx, r, 0.0, hg_white(HG_HAIR));
    CGImageRef img = (__bridge CGImageRef)thumb;
    if (img) {
        CGFloat iw = CGImageGetWidth(img), ih = CGImageGetHeight(img), k = fmax(r.size.width / iw, r.size.height / ih);
        CGContextSetAlpha(ctx, hg_unit(thumbIn.x));
        ac_draw_image(ctx, CGRectMake(CGRectGetMidX(r) - iw * k * 0.5, CGRectGetMidY(r) - ih * k * 0.5, iw * k, ih * k), img);
        CGContextSetAlpha(ctx, 1.0);
        if (hov > 0.002) hg_fill(ctx, r, 0.0, hg_white(0.12 * hov));
    }
    CGContextRestoreGState(ctx);
    CGContextBeginPath(ctx);
    ac_add_nested(ctx, CGRectInset(r, 0.25, 0.25), rest - 0.25, AC_CHIP_R - 0.25, foot - 0.25);
    CGContextSetLineWidth(ctx, 0.5);
    CGContextSetStrokeColorWithColor(ctx, hg_white(0.22 + 0.30 * hov).CGColor);
    CGContextStrokePath(ctx);
}
- (void)paint:(HexAnnotElem *)e of:(HexAnnotGroup *)g ctx:(CGContextRef)ctx rect:(CGRect)r {
    CGFloat hov = hg_unit(e->hover.x), prs = hg_unit(e->press.x), x = r.origin.x, w = r.size.width, cx = CGRectGetMidX(r), cy = CGRectGetMidY(r);
    HgTouch at = { hov, prs, 0.0 };
    double s = e->swap.x;
    BOOL still = stage.reduced;
    switch (e->el) {
    case AC_EL_ORB: ac_draw_orb(ctx, cx, cy, clock, hg_unit(meter.voice.level), still || !recLive); break;
    case AC_EL_CLOCK: hg_text(ctx, e->label, HG_F_CLOCK, x, cy, e->w.to + 1.0, -1, hg_white(HG_INK)); break;
    case AC_EL_METER: hg_draw_meter(ctx, x, cy, AC_BAR_H, AC_BARS, AC_BAR_W, AC_BAR_STEP, &meter, clock, still, YES); break;
    case AC_EL_BADGE:
        if (e->glyph == AC_G_DONE) ac_draw_badge(ctx, cx, cy, s, still);
        else if (e->glyph == AC_G_WARN) hg_draw_symbol(ctx, @"exclamationmark.triangle.fill", 15.5, NSFontWeightMedium, cx, cy - 0.5, hg_rgba(HG_AMBER, 1.0));
        else {
            CGContextSetAlpha(ctx, 1.0 - ac_arc_show(g->a.x));
            ac_draw_arc(ctx, cx, cy, clock / AC_ARC_TURN);
        }
        break;
    case AC_EL_TITLE: {
        if (g->mode == AC_SAVED) { ac_text_tail(ctx, e->label, HG_F_LEAD, x, cy, w, hg_white(0.84)); break; }
        NSString *lead = ac_lead(e->label);
        CGFloat lw = lead.length ? hg_line_w(hg_line(lead, HG_F_LEAD)) : 0.0;
        hg_text(ctx, lead, HG_F_LEAD, x, cy, lw + 1.0, -1, hg_white(HG_INK_2 + 0.06));
        hg_text(ctx, [e->label substringFromIndex:lead.length], HG_F_BODY, x + lw, cy, e->w.to - lw + 0.5, -1, hg_white(HG_INK));
        break;
    }
    case AC_EL_DETAIL: hg_text(ctx, e->label, HG_F_SMALL, x, cy, e->w.to + 0.5, -1, hg_white(HG_INK_2)); break;
    case AC_HIT_PEN: ac_draw_pen(ctx, r, &pen, hov, prs); break;
    case AC_HIT_STOP: ac_draw_stop(ctx, r, hov, prs); break;
    case AC_HIT_X: case AC_HIT_DISMISS:
        hg_draw_control(ctx, r, AC_CHIP_R, HG_QUIET, at, YES);
        ac_icon(ctx, AC_G_X, cx, cy, 11.5, NSFontWeightSemibold, hg_control_ink(HG_QUIET, at, YES, YES));
        break;
    case AC_HIT_DISCARD: case AC_HIT_KEEP: {
        int kind = e->el == AC_HIT_DISCARD ? HG_STOP : HG_SOFT;
        hg_draw_control(ctx, r, AC_CHIP_R, kind, at, YES);
        hg_text(ctx, e->label, HG_F_BODY, x + AC_CHIP_PX, cy, w, -1, hg_control_ink(kind, at, NO, YES));
        break;
    }
    case AC_HIT_THUMB: [self paintThumb:r hover:hov ctx:ctx]; break;
    case AC_HIT_COPY: {
        // The sheets fade while a tick writes itself, and come back as it fades.
        BOOL named = e->label.length > 0, done = e->glyph == AC_G_CHECK;
        double tick = done ? s : e->oldGlyph == AC_G_CHECK ? 1.0 - hg_unit(s) : 0.0;
        CGFloat ix = named ? x + 20.0 : cx;
        int kind = named ? HG_SOLID : HG_QUIET;
        NSColor *ink = hg_control_ink(kind, at, NO, YES);
        hg_draw_control(ctx, r, AC_CHIP_R, kind, at, YES);
        CGContextSetAlpha(ctx, hg_unit(1.0 - 2.2 * tick));
        ac_icon(ctx, AC_G_COPY, ix, cy, 12.5, NSFontWeightMedium, ink);
        CGContextSetAlpha(ctx, done ? 1.0 : hg_unit(tick * 1.6));
        ac_check(ctx, ix, cy, 12.0, done ? (s - 0.2) / 0.8 : 1.0, named ? ink : hg_rgba(HG_GREEN, 1.0));
        CGContextSetAlpha(ctx, 1.0);
        if (named) hg_text(ctx, e->label, HG_F_BODY, x + 32.0, cy, w, -1, ink);
        break;
    }
    case AC_HIT_ALWAYS_POST: {
        // The word never moves; ellipsis yields to a tick in place, and the chip lights while open.
        double on = e->glyph == AC_G_CHECK ? hg_unit(s) : e->oldGlyph ? 1.0 - hg_unit(s) : 0.0;
        CGFloat lit = fmax(alwaysOpen ? 0.72 : 0.0, 0.72 * hg_unit(alwaysPop->open.x));
        hg_draw_control(ctx, r, AC_CHIP_R, HG_SOFT, (HgTouch){ hov, prs, lit * (1.0 - 0.35 * on) }, YES);
        if (lit > 0.01) hg_stroke(ctx, r, AC_CHIP_R, 0.5, hg_mix(0xFFFFFF, 0.20 * lit, HG_GREEN, 0.42 * lit, on));
        NSColor *ink = hg_mix(0xFFFFFF, 0.90 + 0.08 * lit, lit > 0.01 ? 0x5CE07E : HG_GREEN, 1.0, on);
        CGFloat baseW = hg_text_w(@"Always", HG_F_BODY);
        if (on <= 0.001 || on >= 0.999) {
            hg_text(ctx, e->label, HG_F_BODY, x + AC_CHIP_PX, cy, 96.0, -1, ink);
        } else {
            hg_text(ctx, @"Always", HG_F_BODY, x + AC_CHIP_PX, cy, 96.0, -1, ink);
            CGContextSetAlpha(ctx, hg_unit(1.0 - 1.8 * on));
            hg_text(ctx, @"\u2026", HG_F_BODY, x + AC_CHIP_PX + hg_line_w(hg_line(@"Always", HG_F_BODY)), cy, 24.0, -1, ink);
            CGContextSetAlpha(ctx, 1.0);
        }
        ac_check(ctx, x + AC_CHIP_PX + baseW + 9.5, cy, 10.5, (on - 0.2) / 0.8, ink);
        break;
    }
    case AC_HIT_UNDO:
        hg_draw_control(ctx, r, AC_CHIP_R, HG_SOFT, at, YES);
        ac_draw_ring(ctx, x + 16.0, cy, e->value, hg_white(0.18), hg_white(0.92));
        hg_text(ctx, e->label, HG_F_BODY, x + 31.0, cy, 90.0, -1, hg_control_ink(HG_SOFT, at, NO, YES));
        break;
    default: break;
    }
}
@end

#endif