// Live Annotate overlay for Blood Hex: ephemeral ink canvas (hold-Shift / hold-shortcut / pen
// toggle drawing, start edge glow, real passthrough clicks) plus the glass island under the menu bar
// (annot_capsule_view.h) for recording and post-capture result states.
// open() flags: bit 0 = start click-through, bit 1 = hide canvas from screen recording,
// bit 2 = canvas only (no capsule, no glow/hint; Esc emits action 2).
// Actions: 1 Done, 2 Cancel, 3 PenToggle, 10 DismissResult, 11 Copy, 12 Inspect, 13 Always, 14 Undo,
// 100+i SendTo(i), 10000+i SendToAlways(i) (i < 1000).
#import "hex_host.h"
#import "annot_capsule_view.h"
#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import <CoreGraphics/CoreGraphics.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#include <dlfcn.h>
#import <math.h>
#import <string.h>

enum { ANNOT_F_PASSTHROUGH = 1, ANNOT_F_HIDE_FROM_REC = 2, ANNOT_F_CANVAS_ONLY = 4 };
enum {
    ANNOT_ACT_DONE = 1, ANNOT_ACT_CANCEL = 2, ANNOT_ACT_PEN = 3,
    ANNOT_ACT_DISMISS = 10, ANNOT_ACT_COPY = 11, ANNOT_ACT_INSPECT = 12,
    ANNOT_ACT_ALWAYS = 13, ANNOT_ACT_UNDO = 14, ANNOT_ACT_ALWAYS_REMOVE = 15,
    ANNOT_ACT_SEND = 100, ANNOT_ACT_SEND_ALWAYS = 10000, ANNOT_ACT_SEND_SPAN = 1000,
    ANNOT_ACT_ALWAYS_SAVE_BASE = 20000,
};
static const CGFloat kInkWidth = 4.5, kStartMove = 3.0, kMinStep = 1.2;
#define ANNOT_RING_CAP 32u

@class HexAnnotController, HexAnnotTSVLine;

static pthread_mutex_t g_annot_mu = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_annot_ring[ANNOT_RING_CAP];
static uint32_t g_annot_ring_head = 0, g_annot_ring_n = 0;
static BOOL g_annot_terminal_latched = NO;
static NSMutableArray<HexAnnotTSVLine *> *g_annot_lines = nil;
static uint64_t g_annot_seq = 0;
static uint64_t g_annot_open_seq = 0;
static uint64_t g_annot_close_seq = 0;
static HexAnnotController *g_annot_ctrl = nil;

static uint64_t annot_now_ms(void) { return (uint64_t)(CACurrentMediaTime() * 1000.0); }

// Non-destructive live ink forwarding into screen_rec_effects.h (canvasOnly mode only).
// Resolved via dlsym so standalone test targets link without screen_rec_mac.m.
static uint64_t g_annot_stroke_seq = 0;
static inline void annot_srfx_begin(uint64_t sid, double qx, double qy, uint32_t rgb, double w, uint32_t tool) {
    typedef void (*Fn)(uint64_t, double, double, uint32_t, double, uint32_t);
    Fn fn = (Fn)dlsym(RTLD_DEFAULT, "srfx_stroke_begin");
    if (fn) fn(sid, qx, qy, rgb, w, tool);
}
static inline void annot_srfx_point(uint64_t sid, double qx, double qy) {
    typedef void (*Fn)(uint64_t, double, double);
    Fn fn = (Fn)dlsym(RTLD_DEFAULT, "srfx_stroke_point");
    if (fn) fn(sid, qx, qy);
}
static inline void annot_srfx_end(uint64_t sid, uint64_t hold_ms, uint64_t fade_ms) {
    typedef void (*Fn)(uint64_t, uint64_t, uint64_t);
    Fn fn = (Fn)dlsym(RTLD_DEFAULT, "srfx_stroke_end");
    if (fn) fn(sid, hold_ms, fade_ms);
}
static inline void annot_srfx_clear(uint64_t fade_ms) {
    typedef void (*Fn)(uint64_t);
    Fn fn = (Fn)dlsym(RTLD_DEFAULT, "srfx_strokes_clear");
    if (fn) fn(fade_ms);
}

// ---- Action ring (guarded by g_annot_mu) ----
static void annot_ring_push_locked(uint64_t a) {
    if (g_annot_ring_n == ANNOT_RING_CAP) {
        g_annot_ring_head = (g_annot_ring_head + 1u) % ANNOT_RING_CAP;
        g_annot_ring_n--;
    }
    g_annot_ring[(g_annot_ring_head + g_annot_ring_n) % ANNOT_RING_CAP] = a;
    g_annot_ring_n++;
}
// Drops stale recording actions (1..3) while keeping result-capsule actions (>= 10).
static void annot_ring_purge_recording_locked(void) {
    uint64_t keep[ANNOT_RING_CAP];
    uint32_t n = 0;
    for (uint32_t i = 0; i < g_annot_ring_n; i++) {
        uint64_t a = g_annot_ring[(g_annot_ring_head + i) % ANNOT_RING_CAP];
        if (a >= ANNOT_ACT_DISMISS) keep[n++] = a;
    }
    for (uint32_t i = 0; i < n; i++) g_annot_ring[i] = keep[i];
    g_annot_ring_head = 0;
    g_annot_ring_n = n;
}
static void annot_ring_purge_dismiss_locked(void) {
    uint64_t keep[ANNOT_RING_CAP];
    uint32_t n = 0;
    for (uint32_t i = 0; i < g_annot_ring_n; i++) {
        uint64_t a = g_annot_ring[(g_annot_ring_head + i) % ANNOT_RING_CAP];
        if (a != ANNOT_ACT_DISMISS) keep[n++] = a;
    }
    for (uint32_t i = 0; i < n; i++) g_annot_ring[i] = keep[i];
    g_annot_ring_head = 0;
    g_annot_ring_n = n;
}
static void annot_ring_purge_result_locked(void) {
    uint64_t keep[ANNOT_RING_CAP];
    uint32_t n = 0;
    for (uint32_t i = 0; i < g_annot_ring_n; i++) {
        uint64_t a = g_annot_ring[(g_annot_ring_head + i) % ANNOT_RING_CAP];
        if (a < ANNOT_ACT_DISMISS) keep[n++] = a;
    }
    for (uint32_t i = 0; i < n; i++) g_annot_ring[i] = keep[i];
    g_annot_ring_head = 0;
    g_annot_ring_n = n;
}
static BOOL annot_set_action_for(uint64_t seq, uint64_t a) {
    BOOL accepted = NO;
    pthread_mutex_lock(&g_annot_mu);
    if (seq != 0 && seq == g_annot_open_seq && seq > g_annot_close_seq && !g_annot_terminal_latched) {
        if (a == ANNOT_ACT_DONE || a == ANNOT_ACT_CANCEL) {
            g_annot_terminal_latched = YES;
            if (a == ANNOT_ACT_CANCEL && g_annot_lines) [g_annot_lines removeAllObjects];
        }
        annot_ring_push_locked(a);
        accepted = YES;
    }
    pthread_mutex_unlock(&g_annot_mu);
    if (accepted) hex_mac_wake_ui();
    return accepted;
}
static void annot_push_result_action(uint64_t a) {
    pthread_mutex_lock(&g_annot_mu);
    annot_ring_push_locked(a);
    pthread_mutex_unlock(&g_annot_mu);
    hex_mac_wake_ui();
}

#import "annot_overlay_canvas.h"

@interface HexAnnotController (Always)
- (void)setAlwaysOpen:(BOOL)open animate:(BOOL)anim;
- (BOOL)handleAlwaysKey:(NSEvent *)e;
@end

@implementation HexAnnotController
- (instancetype)init {
    self = [super init];
    if (self) { strokes = [NSMutableArray array]; thumbPathCur = @""; }
    return self;
}
- (void)dealloc {
    [link invalidate];
    [deadline invalidate];
    for (id mon in @[ localMon ?: NSNull.null, globalMon ?: NSNull.null, escLocal ?: NSNull.null, escGlobal ?: NSNull.null,
                      mouseLocal ?: NSNull.null, mouseGlobal ?: NSNull.null ]) {
        if (mon != NSNull.null) [NSEvent removeMonitor:mon];
    }
}

// ---- Open ----
// `old` is the capsule still on screen from the last capture, if any.
- (BOOL)openRectX:(double)x y:(double)y w:(double)w h:(double)h flags:(uint64_t)flags from:(HexAnnotController *)old {
    NSArray<NSScreen *> *screens = NSScreen.screens;
    if (screens.count == 0) return NO;
    passthrough = (flags & ANNOT_F_PASSTHROUGH) != 0;
    hideFromRec = (flags & ANNOT_F_HIDE_FROM_REC) != 0;
    canvasOnly = (flags & ANNOT_F_CANVAS_ONLY) != 0;
    capStart = openedAt = annot_now_ms();
    CGFloat primaryH = (CGFloat)CGDisplayBounds(CGMainDisplayID()).size.height;
    BOOL full = (w <= 0.0 || h <= 0.0);
    NSScreen *sc = nil;
    if (!full) {
        NSPoint mid = NSMakePoint((CGFloat)(x + w * 0.5), primaryH - (CGFloat)(y + h * 0.5));
        for (NSScreen *s in screens) if (NSPointInRect(mid, s.frame)) { sc = s; break; }
    } else {
        sc = annot_screen_under_mouse();
    }
    if (!sc) sc = [NSScreen mainScreen] ?: screens.firstObject;
    screen = sc;
    screenFrame = sc.frame;
    NSRect sf = screenFrame;
    double fw = full ? (double)sf.size.width : w, fh = full ? (double)sf.size.height : h;
    targetFW = (long long)llround(fw);
    targetFH = (long long)llround(fh);
    CGFloat appX = full ? 0.0 : (CGFloat)(x - sf.origin.x);
    CGFloat appY = full ? 0.0 : (CGFloat)(y - (primaryH - NSMaxY(sf)));
    targetRect = NSMakeRect(appX, appY, (CGFloat)fw, (CGFloat)fh);

    HexAnnotPanel *cp = annot_make_panel(sf, 8, @"HexAnnotCanvas");
    // Screen-recording live ink (canvasOnly) is always excluded from SCK (even when
    // opened mid-take or when show_overlays_in_recordings is on) and saved in .hex-layers.json.
    if (canvasOnly) cp.sharingType = NSWindowSharingNone;
    else if (hideFromRec) hg_overlay_apply_sharing(cp);
    else cp.sharingType = NSWindowSharingReadOnly;
    cp.hasShadow = NO;
    cp.acceptsMouseMovedEvents = YES; // so the capsule above can tell when the pointer reaches it
    canvas = [[HexAnnotCanvasView alloc] initWithFrame:NSMakeRect(0, 0, sf.size.width, sf.size.height)];
    canvas.ctrl = self;
    canvas.wantsLayer = YES;
    if (!canvasOnly) [canvas.layer addSublayer:annot_glow_layer(canvas.bounds, sc.backingScaleFactor)];
    cp.contentView = canvas;
    canvasPanel = cp;

    recActive = YES;
    penToggle = (!passthrough && !canvasOnly);
    if (CGEventSourceFlagsState(kCGEventSourceStateCombinedSessionState) & kCGEventFlagMaskShift) waitShiftUp = YES;
    if (!canvasOnly) {
        BOOL morph = old && old->capsulePanel && [[old home] isEqual:sc];
        if (morph) [self adoptCapsuleFrom:old];
        else [self buildCapsule];
        capView->mode = AC_REC;
        capView->recLive = YES;
        ac_stage_enter(&capView->stage);
        turnAt = openedAt;
        [self relayoutCapsule:morph];
        [self syncPen];
    }
    [self applyMouseMode];
    [cp orderFrontRegardless];
    if (canvasOnly || penToggle) [cp makeKeyWindow];
    if (capsulePanel) [capsulePanel orderFrontRegardless];
    [self syncCursor:YES];
    [self installRecordingMonitors];
    canvas.needsDisplay = YES;
    [self runFrames];
    return YES;
}
- (BOOL)openCapsuleOnly {
    NSScreen *sc = annot_screen_under_mouse();
    if (!sc) return NO;
    screen = sc;
    screenFrame = sc.frame;
    return YES;
}

// ---- Monitors ----
- (void)installRecordingMonitors {
    __weak HexAnnotController *ws = self;
    NSEventMask mask = NSEventMaskKeyDown | NSEventMaskFlagsChanged | NSEventMaskMouseMoved |
                       NSEventMaskLeftMouseDragged | NSEventMaskLeftMouseDown;
    localMon = [NSEvent addLocalMonitorForEventsMatchingMask:mask handler:^NSEvent *(NSEvent *e) {
        HexAnnotController *s = ws;
        return (s && [s handleEvent:e global:NO]) ? nil : e;
    }];
    globalMon = [NSEvent addGlobalMonitorForEventsMatchingMask:mask handler:^(NSEvent *e) {
        HexAnnotController *s = ws;
        if (s) (void)[s handleEvent:e global:YES];
    }];
}
- (void)removeRecordingMonitors {
    if (localMon) { [NSEvent removeMonitor:localMon]; localMon = nil; }
    if (globalMon) { [NSEvent removeMonitor:globalMon]; globalMon = nil; }
}
// The picker types into a window of its own, a clear point behind the pill. Making the capsule key
// instead would mean ordering it out to give the keyboard back, which blinks it mid-morph.
- (void)installEscMonitors {
    if (escLocal || escGlobal) return;
    if (capsulePanel.isVisible) {
        NSRect f = capsulePanel.frame;
        keyPanel = annot_make_panel(NSMakeRect(NSMidX(f) + capView->stage.dx.to, NSMaxY(f) - AC_PAD_TOP - AC_H * 0.5, 1.0, 1.0), 11, @"HexAnnotKeys");
        keyPanel.sharingType = NSWindowSharingNone;
        keyPanel.hasShadow = NO;
        keyPanel.ignoresMouseEvents = YES;
        keyPanel.allowKey = YES;
        [keyPanel orderFrontRegardless];
        [keyPanel makeKeyWindow];
    }
    __weak HexAnnotController *ws = self;
    NSEventMask m = NSEventMaskKeyDown | NSEventMaskFlagsChanged | NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown;
    escLocal = [NSEvent addLocalMonitorForEventsMatchingMask:m handler:^NSEvent *(NSEvent *e) {
        HexAnnotController *s = ws;
        if (!s || !s->capView || (!s->capView->dropOpen && !s->capView->alwaysOpen)) return e;
        if (e.type == NSEventTypeFlagsChanged) {
            if (s->capView->dropOpen) {
                BOOL sh = (e.modifierFlags & NSEventModifierFlagShift) != 0;
                if (s->capView->picker->shiftHeld != sh) {
                    s->capView->picker->shiftHeld = sh;
                    [s runFrames];
                }
            }
            return e;
        }
        if (e.type == NSEventTypeKeyDown) {
            BOOL handled = s->capView->alwaysOpen ? [s handleAlwaysKey:e] : [s handlePickerKey:e];
            return handled ? nil : e;
        }
        [s closeDropIfOutside];
        return e;
    }];
    NSEventMask gm = NSEventMaskKeyDown | NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown;
    escGlobal = [NSEvent addGlobalMonitorForEventsMatchingMask:gm handler:^(NSEvent *e) {
        HexAnnotController *s = ws;
        if (!s || !s->capView || (!s->capView->dropOpen && !s->capView->alwaysOpen)) return;
        if (e.type != NSEventTypeKeyDown) [s closeDropIfOutside];
        else if (e.keyCode == 53) dispatch_async(dispatch_get_main_queue(), ^{
            [ws setDropOpen:NO animate:YES];
            [ws setAlwaysOpen:NO animate:YES];
        });
    }];
}
- (void)closeDropIfOutside {
    if ([self overCapsule]) return;
    __weak HexAnnotController *ws = self;
    dispatch_async(dispatch_get_main_queue(), ^{
        [ws setDropOpen:NO animate:YES];
        [ws setAlwaysOpen:NO animate:YES];
    });
}
- (void)removeEscMonitors {
    if (escLocal) { [NSEvent removeMonitor:escLocal]; escLocal = nil; }
    if (escGlobal) { [NSEvent removeMonitor:escGlobal]; escGlobal = nil; }
    [keyPanel orderOut:nil];
    [keyPanel close];
    keyPanel = nil;
}
- (BOOL)handleEvent:(NSEvent *)e global:(BOOL)global {
    if (!recActive) return NO;
    switch (e.type) {
    case NSEventTypeKeyDown:
        if (e.keyCode == 53) return [self handleEsc];
        if (!canvasOnly && !active && (CGEventSourceFlagsState(kCGEventSourceStateCombinedSessionState) & kCGEventFlagMaskShift)) {
            waitShiftUp = YES;
            [self updatePointerDraw];
        }
        return NO;
    case NSEventTypeFlagsChanged:
        [self updatePointerDraw];
        return NO;
    case NSEventTypeMouseMoved:
    case NSEventTypeLeftMouseDragged:
        [self pointerMoved];
        return NO;
    case NSEventTypeLeftMouseDown:
        if (!global && [self overCapsule]) return NO;
        [self emitPassthroughClick];
        return NO;
    default:
        return NO;
    }
}
// Esc never cancels a recording; it only leaves pen mode or closes the dropdown.
- (BOOL)handleEsc {
    if (canvasOnly) return annot_set_action_for(openSeq, ANNOT_ACT_CANCEL);
    if (penToggle) { [self setPen:NO notify:YES]; return YES; }
    if (capView && capView->dropOpen) { [self setDropOpen:NO animate:YES]; return YES; }
    if (capView && capView->alwaysOpen) { [self setAlwaysOpen:NO animate:YES]; return YES; }
    return NO;
}

// ---- Drawing modes ----
- (BOOL)mouseDrawing { return recActive && (canvasOnly ? !passthrough : penToggle); }
// Non-activating panels do not get AppKit cursor rects while Hex is inactive, so drive NSCursor directly.
- (void)setPenCursor:(BOOL)on force:(BOOL)force {
    if (on) {
        NSCursor *pen = annot_pen_cursor();
        if (force || !penCursorSet || NSCursor.currentCursor != pen) [pen set];
        penCursorSet = YES;
    } else if (penCursorSet) {
        penCursorSet = NO;
        if (NSCursor.currentCursor == annot_pen_cursor()) [[NSCursor arrowCursor] set];
    }
}
- (void)syncCursorAt:(NSPoint)p covered:(BOOL)covered force:(BOOL)force {
    [self setPenCursor:annot_wants_pen_cursor([self mouseDrawing], NSPointInRect(p, targetRect), covered) force:force];
}
- (NSPoint)pointerLocation { return [NSEvent mouseLocation]; }
- (void)syncCursor:(BOOL)force {
    if (!canvasPanel || !canvasPanel.isVisible || ![self mouseDrawing]) { [self setPenCursor:NO force:NO]; return; }
    NSPoint loc = [self pointerLocation];
    BOOL covered = !(active && !activeFromPtr) && ([self overCapsule] || annot_canvas_covered_at(canvasPanel, loc));
    [self syncCursorAt:[self canvasPoint:loc] covered:covered force:force];
}
- (void)applyMouseMode {
    BOOL md = [self mouseDrawing];
    canvasPanel.ignoresMouseEvents = !md;
    canvasPanel.allowKey = md;
    if (md && canvasPanel.isVisible) [canvasPanel makeKeyWindow];
    else annot_drop_key(canvasPanel, capsulePanel);
    if (canvas) {
        [canvas updateTrackingAreas];
        [canvasPanel invalidateCursorRectsForView:canvas];
    }
    [self syncCursor:YES];
}
- (void)setPen:(BOOL)on notify:(BOOL)notify {
    if (canvasOnly || !recActive || penToggle == on) return;
    if (active && !activeFromPtr) [self endStroke];
    penToggle = on;
    [self applyMouseMode];
    if (notify) (void)annot_set_action_for(openSeq, ANNOT_ACT_PEN);
    [self updatePointerDraw];
}
- (void)setHoldDraw:(BOOL)on {
    if (!recActive || canvasOnly) { holdDraw = NO; return; }
    if (holdDraw == on) return;
    holdDraw = on;
    waitShiftUp = YES;
    [self updatePointerDraw];
}
- (NSPoint)canvasPoint:(NSPoint)loc {
    NSRect cf = canvasPanel ? canvasPanel.frame : screenFrame;
    return NSMakePoint(loc.x - cf.origin.x, NSMaxY(cf) - loc.y);
}
- (void)updatePointerDraw {
    BOOL want = NO, wantLaser = NO;
    if (recActive && !canvasOnly) {
        CGEventFlags f = CGEventSourceFlagsState(kCGEventSourceStateCombinedSessionState);
        if (!(f & kCGEventFlagMaskShift)) waitShiftUp = NO;
        else if (f & (kCGEventFlagMaskCommand | kCGEventFlagMaskControl)) waitShiftUp = YES;
        AcPenState s = annot_pen_state(f, penToggle, holdDraw, waitShiftUp, NO, NO);
        want = !s.locked && s.held;
        wantLaser = want && s.laser;
    }
    if (want && ptrArmed && ptrLaser != wantLaser) {
        if (active && activeFromPtr) [self endStroke];
        ptrLaser = wantLaser;
        ptrHasAnchor = NO;
    } else if (want && !ptrArmed) {
        ptrArmed = YES;
        ptrLaser = wantLaser;
        ptrHasAnchor = NO;
        [self runFrames];
        [self pointerMoved];
    } else if (!want && ptrArmed) {
        if (active && activeFromPtr) [self endStroke];
        ptrArmed = NO;
        ptrLaser = NO;
        ptrHasAnchor = NO;
        [canvas setNeedsDisplayInRect:annot_dot_rect(ptrPos)];
    }
    [self syncPen];
}
- (void)pointerMoved {
    if (!ptrArmed || !canvas) return;
    NSPoint p = [self canvasPoint:[NSEvent mouseLocation]];
    if (p.x == ptrPos.x && p.y == ptrPos.y && (active || ptrHasAnchor)) return;
    [canvas setNeedsDisplayInRect:annot_dot_rect(ptrPos)];
    ptrPos = p;
    ptrIn = NSPointInRect(p, targetRect);
    [canvas setNeedsDisplayInRect:annot_dot_rect(p)];
    if (!ptrIn) {
        if (active && activeFromPtr) [self endStroke];
        ptrHasAnchor = NO;
        return;
    }
    if (active) { if (activeFromPtr) [self addPoint:p]; return; }
    if (!ptrHasAnchor) { ptrAnchor = p; ptrHasAnchor = YES; return; }
    if (hypot(p.x - ptrAnchor.x, p.y - ptrAnchor.y) >= kStartMove) {
        [self beginStrokeAt:ptrAnchor fromPointer:YES laser:ptrLaser];
        [self addPoint:p];
    }
}
- (void)emitPassthroughClick {
    if (canvasOnly || !recActive || penToggle || holdDraw || ptrArmed) return;
    NSPoint p = [self canvasPoint:[NSEvent mouseLocation]];
    if (!NSPointInRect(p, targetRect)) return;
    unsigned long long t = (unsigned long long)(annot_now_ms() - capStart);
    long long nx = 0, ny = 0;
    [self normPoint:p x:&nx y:&ny];
    NSString *row = [NSString stringWithFormat:@"%llu\t%llu\t%lld\t%lld\tclick\t#FF3B30\t0.0\t%lld,%lld,0\n", t, t, targetFW, targetFH, nx, ny];
    annot_push_line_for(openSeq, annot_make_line(row));
}

// ---- Strokes ----
- (void)normPoint:(NSPoint)p x:(long long *)ox y:(long long *)oy {
    NSRect r = targetRect;
    double nx = r.size.width > 0.0 ? ((double)p.x - r.origin.x) / r.size.width * 10000.0 : 0.0;
    double ny = r.size.height > 0.0 ? ((double)p.y - r.origin.y) / r.size.height * 10000.0 : 0.0;
    long long ix = llround(nx), iy = llround(ny);
    *ox = ix < 0 ? 0 : (ix > 10000 ? 10000 : ix);
    *oy = iy < 0 ? 0 : (iy > 10000 ? 10000 : iy);
}
- (NSString *)serializeStroke:(HexAnnotStroke *)s {
    NSString *tool = s->laser ? @"5" : @"0";
    NSString *col = s->laser ? @"#FF2930" : @"#FF3B30";
    NSMutableString *m = [NSMutableString stringWithFormat:@"%llu\t%llu\t%lld\t%lld\t%@\t%@\t4.5\t",
                          (unsigned long long)s->t0, (unsigned long long)s->t1, targetFW, targetFH, tool, col];
    for (NSUInteger i = 0; i < s->points.count; i++) {
        long long nx = 0, ny = 0;
        [self normPoint:s->points[i].pointValue x:&nx y:&ny];
        if (i > 0) [m appendString:@","];
        uint64_t pt = s->dts[i].unsignedLongLongValue;
        uint64_t dt = pt >= s->t0 ? (pt - s->t0) : 0;
        [m appendFormat:@"%lld,%lld,%llu", nx, ny, (unsigned long long)dt];
    }
    [m appendString:@"\n"];
    return m;
}
- (void)quartzPoint:(NSPoint)p x:(double *)qx y:(double *)qy {
    NSRect cf = canvasPanel ? canvasPanel.frame : screenFrame;
    CGFloat primaryH = (CGFloat)CGDisplayBounds(CGMainDisplayID()).size.height;
    *qx = (double)(cf.origin.x + p.x);
    *qy = (double)((primaryH - NSMaxY(cf)) + p.y);
}
- (void)beginStrokeAt:(NSPoint)p fromPointer:(BOOL)fromPtr laser:(BOOL)laser {
    uint64_t now = annot_now_ms(), t = now - capStart;
    HexAnnotStroke *s = [[HexAnnotStroke alloc] init];
    s->strokeId = ++g_annot_stroke_seq;
    s->t0 = t;
    s->t1 = t;
    s->laser = laser;
    [s->points addObject:[NSValue valueWithPoint:p]];
    [s->dts addObject:@(t)];
    s->bbox = NSMakeRect(p.x, p.y, 0.0, 0.0);
    active = s;
    activeFromPtr = fromPtr;
    if (canvasOnly) {
        double qx = 0.0, qy = 0.0;
        [self quartzPoint:p x:&qx y:&qy];
        annot_srfx_begin(s->strokeId, qx, qy, laser ? 0xFF2930u : 0xFF3B30u, (double)kInkWidth, laser ? 1u : 0u);
    }
    if (!laser) [canvas setNeedsDisplayInRect:annot_pad(s->bbox, kInkWidth * 2.5)];
    [self syncPen];
    [self runFrames];
}
- (void)addPoint:(NSPoint)p {
    HexAnnotStroke *s = active;
    if (!s) return;
    uint64_t t = annot_now_ms() - capStart;
    s->t1 = t;
    NSPoint last = s->points.lastObject.pointValue;
    if (hypot(p.x - last.x, p.y - last.y) < kMinStep) return;
    if (s->points.count >= 1500u) {
        NSMutableArray<NSValue *> *np = [NSMutableArray arrayWithCapacity:800];
        NSMutableArray<NSNumber *> *nd = [NSMutableArray arrayWithCapacity:800];
        for (NSUInteger i = 0; i < s->points.count; i += 2) { [np addObject:s->points[i]]; [nd addObject:s->dts[i]]; }
        if (s->points.count > 1 && (s->points.count % 2) == 0) { [np addObject:s->points.lastObject]; [nd addObject:s->dts.lastObject]; }
        s->points = np;
        s->dts = nd;
    }
    NSRect dirty = NSMakeRect(p.x, p.y, 0.0, 0.0);
    annot_bbox_add(&dirty, last);
    NSUInteger n = s->points.count;
    if (n >= 2) annot_bbox_add(&dirty, s->points[n - 2].pointValue);
    [s->points addObject:[NSValue valueWithPoint:p]];
    [s->dts addObject:@(t)];
    annot_bbox_add(&s->bbox, p);
    if (canvasOnly) {
        double qx = 0.0, qy = 0.0;
        [self quartzPoint:p x:&qx y:&qy];
        annot_srfx_point(s->strokeId, qx, qy);
    }
    if (!s->laser) [canvas setNeedsDisplayInRect:annot_pad(dirty, kInkWidth * 3.0)]; // a laser moves with the next frame
}
- (void)endStroke {
    HexAnnotStroke *s = active;
    if (!s) return;
    active = nil;
    activeFromPtr = NO;
    uint64_t now = annot_now_ms(), t = now - capStart;
    if (s->t1 < t) s->t1 = t;
    if (canvasOnly) {
        uint64_t hold = s->laser ? 0u : 1800u;
        uint64_t fade = s->laser ? (uint64_t)HEX_ANNOT_LASER_TAIL_MS : 800u;
        annot_srfx_end(s->strokeId, hold, fade);
    }
    annot_push_line_for(openSeq, annot_make_line([self serializeStroke:s]));
    s->liftAt = now;
    [strokes addObject:s];
    [self syncPen];
    [self runFrames];
}
- (void)canvasDown:(NSPoint)p laser:(BOOL)laser {
    if (![self mouseDrawing] || !NSPointInRect(p, targetRect)) return;
    [self setPenCursor:YES force:YES];
    if (active) [self endStroke];
    [self beginStrokeAt:p fromPointer:NO laser:laser];
}
- (void)canvasDrag:(NSPoint)p {
    if (!active || activeFromPtr) return;
    if (!NSPointInRect(p, targetRect)) { [self endStroke]; [self setPenCursor:NO force:NO]; return; }
    [self addPoint:p];
}
- (void)canvasUp:(NSPoint)p {
    if (active && !activeFromPtr) {
        if (NSPointInRect(p, targetRect)) [self addPoint:p];
        [self endStroke];
    }
    [self syncCursor:YES];
}
- (CGFloat)alphaFor:(HexAnnotStroke *)s now:(uint64_t)now {
    if (s->liftAt == 0) return 1.0;
    uint64_t hold = canvasOnly ? 1800 : 650, fade = canvasOnly ? 800 : 650;
    uint64_t age = now > s->liftAt ? now - s->liftAt : 0;
    if (age <= hold) return 1.0;
    if (age >= hold + fade) return 0.0;
    double t = (double)(age - hold) / (double)fade;
    return (CGFloat)((1.0 - t) * (1.0 - t));
}

@end

#import "annot_overlay_capsule.h"

// ---- Main-thread glue ----
static void annot_close_main(uint64_t close_seq) {
    HexAnnotController *c = g_annot_ctrl;
    if (!c || c->openSeq > close_seq) return;
    // A result capsule (or a Stop the user just clicked) outlives the recording overlay.
    if (c->capView && !c->dismissing && (c->capView->mode != AC_REC || c->stopRequested)) {
        if (c->recActive) [c stopRecordingParts];
        c->openSeq = 0;
        if (c->capView->mode == AC_REC) [c showLocalProcessing];
        return;
    }
    [c leave];
}
static BOOL annot_open_main(uint64_t seq, double x, double y, double w, double h, uint64_t flags) {
    pthread_mutex_lock(&g_annot_mu);
    BOOL current = (seq == g_annot_open_seq && seq > g_annot_close_seq);
    pthread_mutex_unlock(&g_annot_mu);
    if (!current) return NO;
    HexAnnotController *old = g_annot_ctrl;
    g_annot_ctrl = nil;
    HexAnnotController *c = [[HexAnnotController alloc] init];
    c->openSeq = seq;
    BOOL openOk = [c openRectX:x y:y w:w h:h flags:flags from:old];
    [old leave]; // on its own spring, unless `c` took its capsule over
    pthread_mutex_lock(&g_annot_mu);
    BOOL stillCurrent = (seq == g_annot_open_seq && seq > g_annot_close_seq);
    if (!openOk && stillCurrent) g_annot_close_seq = seq;
    pthread_mutex_unlock(&g_annot_mu);
    if (!openOk || !stillCurrent) { [c teardown]; return NO; }
    g_annot_ctrl = c;
    [c syncCursor:YES];
    return YES;
}
static void annot_apply_update(uint64_t open_seq, uint64_t seq, uint64_t elapsed_ms, float mic_level) {
    pthread_mutex_lock(&g_annot_mu);
    BOOL ok = (open_seq != 0 && open_seq == g_annot_open_seq && seq == g_annot_seq && open_seq > g_annot_close_seq);
    uint64_t cseq = g_annot_close_seq;
    pthread_mutex_unlock(&g_annot_mu);
    if (cseq > open_seq) { annot_close_main(cseq); return; }
    if (!ok) return;
    HexAnnotController *c = g_annot_ctrl;
    if (c && c->openSeq == open_seq) [c applyElapsed:elapsed_ms mic:mic_level];
}
static void annot_run_main(void (^work)(void)) {
    if ([NSThread isMainThread]) { @autoreleasepool { work(); } return; }
    dispatch_async(dispatch_get_main_queue(), ^{ @autoreleasepool { work(); } });
}
#define ANNOT_STR_CAP 65536u
#define ANNOT_SESSIONS_TSV_CAP (1024u * 1024u)
static NSString *annot_str_cap(const uint8_t *p, uint64_t n, uint64_t cap) {
    if (!p || n == 0) return @"";
    uint64_t safe = hex_utf8_safe_prefix((const char *)p, n, cap);
    if (safe == 0) return @"";
    NSString *s = [[NSString alloc] initWithBytes:p length:(NSUInteger)safe encoding:NSUTF8StringEncoding];
    return s ?: @"";
}
static NSString *annot_str(const uint8_t *p, uint64_t n) { return annot_str_cap(p, n, ANNOT_STR_CAP); }
static NSString *annot_one_line(NSString *s) {
    NSArray<NSString *> *parts = [s componentsSeparatedByCharactersInSet:[NSCharacterSet controlCharacterSet]];
    return [[parts componentsJoinedByString:@" "] stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceCharacterSet]];
}
static void annot_set_result_main(uint64_t kind, NSString *title, NSString *detail, NSString *thumb, NSString *sessions) {
    HexAnnotController *c = g_annot_ctrl;
    if (kind == 0) {
        if (c) {
            c->stopRequested = NO;
            if (!c->recActive) [c dismissResult:NO];
        }
        return;
    }
    NSInteger oldMode = (c && c->capView) ? c->capView->mode : AC_REC;
    pthread_mutex_lock(&g_annot_mu);
    if ((kind == AC_SAVED && oldMode == AC_SAVED) || (kind == AC_SENT && oldMode == AC_SENT)) annot_ring_purge_dismiss_locked();
    else annot_ring_purge_result_locked();
    pthread_mutex_unlock(&g_annot_mu);
    if (!c) {
        c = [[HexAnnotController alloc] init];
        if (![c openCapsuleOnly]) return;
        g_annot_ctrl = c;
    }
    [c showResultKind:(NSInteger)kind title:title detail:detail thumbPath:thumb sessions:sessions];
}

// ---- C ABI ----
uint64_t hex_mac_annot_overlay_open(double x, double y, double w, double h, uint64_t start_passthrough) {
    if (!NSApp) return 0;
    pthread_mutex_lock(&g_annot_mu);
    uint64_t seq = ++g_annot_seq;
    g_annot_open_seq = seq;
    g_annot_terminal_latched = NO;
    g_annot_ring_head = 0;
    g_annot_ring_n = 0;
    if (g_annot_lines) [g_annot_lines removeAllObjects];
    pthread_mutex_unlock(&g_annot_mu);
    if ([NSThread isMainThread]) { @autoreleasepool { return annot_open_main(seq, x, y, w, h, start_passthrough) ? 1 : 0; } }
    dispatch_async(dispatch_get_main_queue(), ^{
        @autoreleasepool {
            if (!annot_open_main(seq, x, y, w, h, start_passthrough)) {
                BOOL wake = NO;
                pthread_mutex_lock(&g_annot_mu);
                if (seq == g_annot_open_seq && g_annot_close_seq == seq && !g_annot_terminal_latched) {
                    g_annot_terminal_latched = YES;
                    annot_ring_push_locked(ANNOT_ACT_CANCEL);
                    wake = YES;
                }
                pthread_mutex_unlock(&g_annot_mu);
                if (wake) hex_mac_wake_ui();
            }
        }
    });
    return 1;
}
uint64_t hex_mac_annot_overlay_update(uint64_t elapsed_ms, float mic_level) {
    if (!NSApp) return 0;
    pthread_mutex_lock(&g_annot_mu);
    uint64_t open_seq = g_annot_open_seq;
    if (open_seq == 0 || open_seq <= g_annot_close_seq) { pthread_mutex_unlock(&g_annot_mu); return 0; }
    uint64_t seq = ++g_annot_seq;
    pthread_mutex_unlock(&g_annot_mu);
    if (![NSThread isMainThread]) {
        dispatch_async(dispatch_get_main_queue(), ^{ @autoreleasepool { annot_apply_update(open_seq, seq, elapsed_ms, mic_level); } });
        return 1;
    }
    @autoreleasepool { annot_apply_update(open_seq, seq, elapsed_ms, mic_level); }
    return g_annot_ctrl ? 1 : 0;
}
uint64_t hex_mac_annot_overlay_poll_action(void) {
    if (!NSApp) return 0;
    uint64_t a = 0;
    pthread_mutex_lock(&g_annot_mu);
    if (g_annot_ring_n > 0) {
        a = g_annot_ring[g_annot_ring_head];
        g_annot_ring_head = (g_annot_ring_head + 1u) % ANNOT_RING_CAP;
        g_annot_ring_n--;
    }
    pthread_mutex_unlock(&g_annot_mu);
    return a;
}
uint64_t hex_mac_annot_overlay_drain_strokes_tsv(uint8_t *out, uint64_t out_cap) {
    if (!NSApp || !out || out_cap == 0) return 0;
    @autoreleasepool {
        uint64_t total = 0;
        pthread_mutex_lock(&g_annot_mu);
        if (!g_annot_lines) g_annot_lines = [[NSMutableArray alloc] init];
        NSUInteger drained = 0;
        for (HexAnnotTSVLine *ln in g_annot_lines) {
            const char *bytes = ln->text.UTF8String;
            uint64_t len = bytes ? (uint64_t)strlen(bytes) : 0;
            if (len == 0) { drained++; continue; }
            if (hex_utf8_safe_prefix(bytes, len, out_cap - total) < len) { if (total == 0) { drained++; continue; } break; }
            memcpy(out + total, bytes, (size_t)len);
            total += len;
            drained++;
        }
        if (drained > 0) [g_annot_lines removeObjectsInRange:NSMakeRange(0, drained)];
        pthread_mutex_unlock(&g_annot_mu);
        return total;
    }
}
uint64_t hex_mac_annot_overlay_set_hold_draw(uint64_t active) {
    if (!NSApp) return 0;
    BOOL on = active != 0;
    annot_run_main(^{
        HexAnnotController *c = g_annot_ctrl;
        if (c) [c setHoldDraw:on];
    });
    return 1;
}
uint64_t hex_mac_annot_capsule_set_result(uint64_t kind, const uint8_t *title, uint64_t title_len, const uint8_t *detail, uint64_t detail_len,
                                          const uint8_t *thumb_path, uint64_t thumb_len, const uint8_t *sessions_tsv, uint64_t sessions_len) {
    if (!NSApp || kind > AC_ERROR) return 0;
    @autoreleasepool {
        NSString *t = annot_one_line(annot_str(title, title_len));
        NSString *d = annot_one_line(annot_str(detail, detail_len));
        NSString *p = annot_str(thumb_path, thumb_len);
        NSString *s = annot_str_cap(sessions_tsv, sessions_len, ANNOT_SESSIONS_TSV_CAP);
        annot_run_main(^{ annot_set_result_main(kind, t, d, p, s); });
    }
    return 1;
}
uint64_t hex_mac_annot_overlay_close(void) {
    if (!NSApp) return 0;
    pthread_mutex_lock(&g_annot_mu);
    uint64_t seq = ++g_annot_seq;
    g_annot_close_seq = seq;
    g_annot_terminal_latched = NO;
    annot_ring_purge_recording_locked();
    pthread_mutex_unlock(&g_annot_mu);
    if ([NSThread isMainThread]) { @autoreleasepool { annot_close_main(seq); } return 1; }
    dispatch_async(dispatch_get_main_queue(), ^{ @autoreleasepool { annot_close_main(seq); } });
    return 1;
}