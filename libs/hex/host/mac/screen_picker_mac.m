#import "hex_host.h"
#import "screen_picker_geom.h"
#import "screen_picker_freeze.h"
#import "screen_picker_options.h"
#import "screen_picker_reticle.h"
#import "screen_picker_toolbar.h"
#import "screen_picker_view.h"
#import "screen_self_filter.h"
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <math.h>
#include <stdlib.h>
#import <dispatch/dispatch.h>
#import <pthread.h>
#import <stdatomic.h>
#import <string.h>
#import <time.h>
#import <unistd.h>

#define WKEY(k) ((__bridge NSString *)(k))
static pthread_mutex_t g_picker_mu = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_picker_seq = 0, g_open_seq = 0, g_picker_close_seq = 0, g_pending_space_seq = 0, g_open_mono_ns = 0;
static uint64_t g_slot_status = 0, g_slot_mode = 0, g_slot_target = 0, g_slot_flags = 0;
static double g_slot_rect[4] = {0.0, 0.0, 0.0, 0.0};
static atomic_uint_fast64_t g_picker_tap_state = 0; // (open_seq << 2) | phase (0=idle, 1=freezing, 2=visible)
static void picker_tap_sync_locked(uint64_t phase) { atomic_store_explicit(&g_picker_tap_state, (phase && g_open_seq > g_picker_close_seq) ? ((g_open_seq << 2) | (phase & 3u)) : 0u, memory_order_release); }

uint64_t hex_sp_shot_timer(void) { return hex_po_snapshot().shot_timer; }
BOOL hex_sp_cursor_info(void) { return hex_po_cursor_info(); }

static BOOL post_result(uint64_t req_seq, uint64_t st, uint64_t m, uint64_t t, const double r4[4], uint64_t fl) {
    BOOL accepted = NO;
    pthread_mutex_lock(&g_picker_mu);
    if (req_seq != 0 && req_seq == g_open_seq && req_seq > g_picker_close_seq) {
        g_picker_close_seq = req_seq; // retire seq so a late freeze completion can never reopen it
        g_slot_status = st; g_slot_mode = m; g_slot_target = t; g_slot_flags = fl;
        for (int i = 0; i < 4; i++) g_slot_rect[i] = r4[i];
        g_open_mono_ns = 0u;
        picker_tap_sync_locked(0u);
        accepted = YES;
    }
    pthread_mutex_unlock(&g_picker_mu);
    if (accepted) hex_mac_wake_ui();
    return accepted;
}
static NSArray<NSDictionary *> *copy_windows(void) {
    CFArrayRef cf = CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID);
    if (!cf) return @[];
    NSArray *raw = CFBridgingRelease(cf); pid_t selfPid = getpid();
    NSMutableArray<NSDictionary *> *out = [NSMutableArray array];
    for (NSDictionary *d in raw) {
        NSNumber *pid = d[WKEY(kCGWindowOwnerPID)], *layer = d[WKEY(kCGWindowLayer)];
        NSNumber *alpha = d[WKEY(kCGWindowAlpha)], *wid = d[WKEY(kCGWindowNumber)];
        NSDictionary *bd = d[WKEY(kCGWindowBounds)]; CGRect r;
        if ((layer && layer.intValue != 0) || (pid && pid.intValue == selfPid && !ssf_is_capturable_self_cg(d, selfPid))) continue;
        if ((alpha && alpha.doubleValue <= 0.01) || !wid) continue;
        if (!bd || !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)bd, &r)) continue;
        if (r.size.width >= 4.0 && r.size.height >= 4.0) [out addObject:d];
    }
    return out;
}

static BOOL picker_seq_current(uint64_t seq) {
    pthread_mutex_lock(&g_picker_mu);
    BOOL ok = (seq != 0 && seq == g_open_seq && seq > g_picker_close_seq);
    pthread_mutex_unlock(&g_picker_mu);
    return ok;
}

static pthread_mutex_t g_frozen_mu = PTHREAD_MUTEX_INITIALIZER;
static HexFrozenEntry *g_pending_frozen = NULL;
static size_t g_pending_frozen_count = 0;
static uint64_t g_pending_frozen_gen = 0;

static void frozen_free_entries(HexFrozenEntry *entries, size_t count) {
    for (size_t i = 0; entries && i < count; i++) { if (entries[i].image) CGImageRelease(entries[i].image); }
    free(entries);
}
static HexFrozenEntry *frozen_swap_pending(HexFrozenEntry *next, size_t next_n, size_t *out_n, uint64_t *out_gen, uint64_t expect_gen) {
    pthread_mutex_lock(&g_frozen_mu);
    if (expect_gen != 0 && g_pending_frozen_gen != expect_gen) { pthread_mutex_unlock(&g_frozen_mu); *out_n = 0; return NULL; }
    HexFrozenEntry *old = g_pending_frozen; *out_n = g_pending_frozen_count;
    g_pending_frozen = next; g_pending_frozen_count = next_n;
    uint64_t gen = ++g_pending_frozen_gen;
    if (gen == 0) gen = ++g_pending_frozen_gen;
    if (out_gen) *out_gen = gen;
    pthread_mutex_unlock(&g_frozen_mu);
    return old;
}
void hex_mac_picker_discard_frozen_images(void) {
    size_t n = 0; frozen_free_entries(frozen_swap_pending(NULL, 0, &n, NULL, 0), n);
}
static void frozen_stage_pending(HexFrozenEntry *entries, size_t count) {
    size_t old_n = 0; uint64_t gen = 0;
    frozen_free_entries(frozen_swap_pending(entries, count, &old_n, &gen, 0), old_n);
    if (!entries || count == 0) return;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(3ull * NSEC_PER_SEC)),
                   dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        size_t n = 0; frozen_free_entries(frozen_swap_pending(NULL, 0, &n, NULL, gen), n);
    });
}
CGImageRef hex_mac_picker_take_frozen_image(uint64_t mode, uint64_t req_id, CGRect rect_cg, uint64_t scale_1x) {
    size_t count = 0;
    HexFrozenEntry *entries = frozen_swap_pending(NULL, 0, &count, NULL, 0);
    size_t best = (mode == 0 || mode == 2) ? hex_picker_select_frozen(entries, count, mode, req_id, rect_cg) : SIZE_MAX;
    if (best == SIZE_MAX || !entries[best].image) { frozen_free_entries(entries, count); return NULL; }
    CGImageRef src = entries[best].image; CGRect bounds = entries[best].bounds_cg;
    entries[best].image = NULL;
    frozen_free_entries(entries, count);
    return hex_picker_crop_scale_image(src, bounds, mode, rect_cg, scale_1x);
}

static HexPickerController *g_picker = nil;
static void teardown_main(void);
static void close_main(uint64_t close_seq);
static void cancel_pending_seq(uint64_t seq) {
    BOOL wake = NO;
    pthread_mutex_lock(&g_picker_mu);
    if (seq != 0u && seq == g_open_seq && seq > g_picker_close_seq) {
        g_picker_close_seq = seq; g_slot_status = 2; g_slot_mode = 0; g_slot_target = 0; g_slot_flags = 0;
        memset(g_slot_rect, 0, sizeof(g_slot_rect)); g_open_mono_ns = 0u; picker_tap_sync_locked(0u); wake = YES;
    }
    pthread_mutex_unlock(&g_picker_mu);
    if (wake) { hex_mac_picker_discard_frozen_images(); hex_mac_wake_ui(); }
}
static BOOL picker_has_visible_panel(HexPickerController *c) {
    if (!c || c->completed || !NSApp || NSApp.isHidden) return NO;
    for (HexPickerPanel *p in c->panels) {
        if (p.isVisible && !p.isMiniaturized) return YES;
    }
    return NO;
}
static void picker_reap_stale_main(uint64_t seq) {
    uint64_t st = atomic_load_explicit(&g_picker_tap_state, memory_order_acquire);
    if ((st >> 2) != seq || (st & 3u) != 2u) return;
    BOOL live = (g_picker && g_picker->openSeq == seq && !g_picker->completed);
    BOOL vis = live && picker_has_visible_panel(g_picker);
    BOOL hidden = (!NSApp || NSApp.isHidden);
    if (!hex_picker_is_stale(2u, 0u, 0u, live ? 1 : 0, vis ? 1 : 0, hidden ? 1 : 0)) return;
    if (live) [g_picker cancel];
    else cancel_pending_seq(seq);
}
// Wait-free tap hook so unmodified Esc/Space work even while another app holds focus behind the non-activating panel.
static uint64_t picker_tap_intercept(uint64_t kind, uint64_t kc, uint64_t mods, uint64_t active_tap) {
    uint64_t st = atomic_load_explicit(&g_picker_tap_state, memory_order_acquire), phase = st & 3u, seq = st >> 2;
    if (phase == 0u || active_tap == 0u || kind != 1u || mods != 0u || hex_po_menu_open()) return 0u;
    if (kc == 53u) { dispatch_async(dispatch_get_main_queue(), ^{ if (g_picker && g_picker->openSeq == seq) [g_picker cancel]; else cancel_pending_seq(seq); }); return 1u; }
    if (kc == 49u) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (g_picker && g_picker->openSeq == seq) {
                if (picker_has_visible_panel(g_picker)) [g_picker handleSpace];
                else [g_picker cancel];
            } else if (phase == 1u) {
                pthread_mutex_lock(&g_picker_mu);
                if (seq == g_open_seq && seq > g_picker_close_seq) g_pending_space_seq = (g_pending_space_seq == seq) ? 0u : seq;
                pthread_mutex_unlock(&g_picker_mu);
            } else {
                cancel_pending_seq(seq);
            }
        });
        return 1u;
    }
    return 0u;
}
static void apply_hover(HexPickerController *c, BOOL has, uint64_t target, CGRect r, NSString *title);

@interface HexPickerController ()
- (void)updateToolbar; - (void)buildToolbarInView:(HexPickerView *)h;
- (void)refreshViews; - (void)syncFrozenLayers; - (void)discardActiveFrozen; - (NSString *)badgeTitle:(NSString *)raw width:(CGFloat)w height:(CGFloat)h;
- (void)onModeButton:(NSButton *)s; - (void)onMicButton:(NSButton *)s;
- (void)onAudioButton:(NSButton *)s; - (void)onStartRecButton:(NSButton *)s; - (void)onTimerButton:(NSButton *)s; - (void)onOptionsButton:(NSButton *)s; - (void)onCancelButton:(NSButton *)s;
@end

@implementation HexPickerController
- (instancetype)initWithMode:(uint64_t)m mic:(BOOL)mic sys:(BOOL)sys frozen:(NSDictionary<NSNumber *, HexFrozenImage *> *)frozen {
    if ((self = [super init])) {
        recWindow = (m == HEX_PICKER_MODE_RECORD_WINDOW);
        mode = recWindow ? 1 : (m <= 4 ? m : 0); recMic = mic; recSys = sys;
        frozenFrames = frozen;
        panels = [NSMutableArray array]; views = [NSMutableArray array];
        windowList = mode == 1 ? copy_windows() : @[];
    }
    return self;
}
- (void)updateToolbar {
    if (hideToolbar || !bar) return;
    HexPickerView *host = toolbarHost;
    HexPickerOptsSnapshot snap = hex_po_snapshot();
    BOOL showFrz = host != nil && host->frozenImage != NULL && hex_picker_frozen_active(mode, snap.shot_timer) != 0;
    [bar overPicture:showFrz];
    [bar setPositionKind:snap.pos_kind normX:snap.pos_x normY:snap.pos_y];
    [bar setDefaultTimer:recWindow ? 0u : snap.default_timer];
    [bar setShotTimer:recWindow ? 0u : snap.shot_timer];
    [bar showMode:mode mic:recMic audio:recSys];
    if (host) [host.window invalidateCursorRectsForView:host];
}
- (void)buildToolbarInView:(HexPickerView *)host {
    if (hideToolbar || !host) return;
    bar = [[HexPickerBar alloc] initOn:host target:self modeAction:@selector(onModeButton:) mic:@selector(onMicButton:)
                                 audio:@selector(onAudioButton:) start:@selector(onStartRecButton:) cancel:@selector(onCancelButton:)];
    if (host && host->screen) {
        NSRect sf = host->screen.frame, vf = host->screen.visibleFrame;
        [bar setVisibleRect:NSMakeRect(vf.origin.x - sf.origin.x, vf.origin.y - sf.origin.y, vf.size.width, vf.size.height)];
    }
    [bar setTimerTarget:self action:@selector(onTimerButton:)];
    [bar setOptionsTarget:self action:@selector(onOptionsButton:)];
    [bar setMovableWithHandler:^(double nx, double ny) {
        hex_po_record_position(HEX_PICKER_POS_CUSTOM, nx, ny);
    }];
    optsMenu = [[HexPickerOptionsMenu alloc] init];
    __weak HexPickerController *weakSelf = self;
    optsMenu.onChange = ^(BOOL discardFrozen) {
        HexPickerController *s = weakSelf;
        if (!s || s->completed) return;
        if (discardFrozen) { [s discardActiveFrozen]; hex_mac_picker_discard_frozen_images(); }
        else { [s syncFrozenLayers]; }
        [s updateToolbar];
        [s refreshViews];
    };
    toolbar = bar->glass.view;
}
- (void)refreshViews { for (HexPickerView *v in views) [v setNeedsDisplay:YES]; }
- (NSString *)badgeTitle:(NSString *)raw width:(CGFloat)w height:(CGFloat)h {
    NSString *title = @""; const char *u = raw.UTF8String;
    if (u) {
        uint64_t n = hex_utf8_safe_prefix(u, (uint64_t)strlen(u), 48);
        NSString *s = n ? [[NSString alloc] initWithBytes:u length:(NSUInteger)n encoding:NSUTF8StringEncoding] : nil;
        if (s) title = s;
    }
    return title.length > 0 ? [NSString stringWithFormat:@"%@  %.0f × %.0f", title, w, h]
                            : [NSString stringWithFormat:@"%.0f × %.0f", w, h];
}
static void apply_hover(HexPickerController *c, BOOL has, uint64_t target, CGRect r, NSString *title) {
    if (c->hasHover == has) {
        if (!has) return;
        if (c->hoverTarget == target && CGRectEqualToRect(c->hoverRectCG, r) && [c->hoverTitle isEqualToString:title]) return;
    }
    c->hasHover = has; c->hoverTarget = has ? target : 0;
    c->hoverRectCG = has ? r : CGRectNull; c->hoverTitle = has ? title : @"";
    [c refreshViews]; }
- (void)mouseMovedAtAppKitPoint:(NSPoint)pt {
    BOOL overAny = NO, overBarAny = NO;
    for (HexPickerView *v in views) {
        BOOL inside = (v.window != nil && v->screen != nil && NSPointInRect(pt, v->screen.frame));
        NSPoint local = inside ? [v convertPoint:[v.window convertPointFromScreen:pt] fromView:nil] : NSZeroPoint;
        BOOL overBar = inside && (v == toolbarHost) && toolbar && !toolbar.hidden && NSPointInRect(local, toolbar.frame);
        if (inside) { overAny = YES; if (overBar) overBarAny = YES; }
        if (v->hasCursor != inside || v->overToolbar != overBar || (inside && !NSEqualPoints(v->cursorPt, local))) {
            hex_rt_invalidate_cursor_move(v, v->hasCursor, v->overToolbar, v->cursorPt, inside, overBar, local, showLoupe && mode == 0 && v->frozenImage != NULL && hex_picker_frozen_active(0u, hex_po_snapshot().shot_timer));
            v->hasCursor = inside; v->overToolbar = overBar; v->cursorPt = local;
        }
    }
    if (!completed) [(overAny && !overBarAny ? hex_rt_blank_cursor() : [NSCursor arrowCursor]) set];
    CGPoint cg = CGPointMake(pt.x, hex_sp_main_height() - pt.y);
    if (mode == 1) {
        BOOL found = NO;
        for (NSDictionary *d in windowList) {
            NSDictionary *bd = d[WKEY(kCGWindowBounds)]; CGRect r;
            if (!bd || !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)bd, &r) || !CGRectContainsPoint(r, cg)) continue;
            NSNumber *wid = d[WKEY(kCGWindowNumber)];
            if (!wid) continue;
            NSString *name = d[WKEY(kCGWindowName)], *owner = d[WKEY(kCGWindowOwnerName)];
            NSString *raw = name.length > 0 ? name : (owner.length > 0 ? owner : @"Window");
            apply_hover(self, YES, (uint64_t)wid.unsignedLongLongValue, r, [self badgeTitle:raw width:r.size.width height:r.size.height]);
            found = YES; break;
        }
        if (!found) apply_hover(self, NO, 0, CGRectNull, @"");
    } else if (mode == 2) {
        BOOL found = NO;
        for (NSScreen *s in [NSScreen screens]) {
            CGRect r = hex_sp_cg_rect(s.frame);
            if (!CGRectContainsPoint(r, cg)) continue;
            apply_hover(self, YES, hex_sp_display_id(s), r, [self badgeTitle:(s.localizedName ?: @"Display") width:r.size.width height:r.size.height]);
            found = YES; break;
        }
        if (!found) apply_hover(self, NO, 0, CGRectNull, @"");
    } else if (hasHover) { apply_hover(self, NO, 0, CGRectNull, @""); }
}
- (void)updateLoupeFromFlags:(NSEventModifierFlags)flags {
    BOOL want = hex_rt_loupe_from_flags(flags);
    if (showLoupe == want) return;
    showLoupe = want;
    if (mode == 0) [self refreshViews];
}
- (void)syncFrozenLayers {
    BOOL show = hex_picker_frozen_active(mode, hex_po_snapshot().shot_timer) != 0;
    for (HexPickerView *v in views) hex_rt_sync_frozen_layer(v->frozenLayer, v->frozenImage, show);
}
- (void)attachFrozen:(NSDictionary<NSNumber *, HexFrozenImage *> *)frozen hideIcons:(BOOL)hideIcons {
    if (completed || frozen.count == 0) return;
    HexPickerOptsSnapshot snap = hex_po_snapshot();
    int sameIcons = (hideIcons == ((snap.flags & HEX_PO_FLAG_HIDE_ICONS) != 0)) ? 1 : 0;
    BOOL changed = NO;
    for (HexPickerView *v in views) {
        if (!hex_picker_can_attach_frozen(mode, snap.shot_timer, completed ? 1 : 0, v->frozenImage != NULL, v->dragging ? 1 : 0, sameIcons)) continue;
        HexFrozenImage *fi = frozen[@(hex_sp_display_id(v->screen))];
        if (fi && fi->image) { v->frozenImage = CGImageRetain(fi->image); v->frozenBoundsCG = fi->boundsCG; changed = YES; }
        hex_rt_sync_frozen_layer(v->frozenLayer, v->frozenImage, YES);
    }
    if (changed) { [self updateToolbar]; [self refreshViews]; }
}
- (void)discardActiveFrozen {
    frozenFrames = nil;
    for (HexPickerView *v in views) hex_rt_release_frozen(&v->frozenImage, &v->frozenLayer, NO);
}
- (BOOL)stageFrozenForCommit {
    size_t n = 0;
    for (HexPickerView *v in views) { if (v->frozenImage && (!v->frozenLayer || !v->frozenLayer.hidden)) n++; }
    if (n == 0) return NO;
    HexFrozenEntry *entries = (HexFrozenEntry *)calloc(n, sizeof(HexFrozenEntry));
    if (!entries) return NO;
    size_t idx = 0;
    for (HexPickerView *v in views) {
        if (!v->frozenImage || (v->frozenLayer && v->frozenLayer.hidden)) continue;
        entries[idx].display_id = hex_sp_display_id(v->screen);
        entries[idx].image = v->frozenImage; entries[idx].bounds_cg = v->frozenBoundsCG;
        v->frozenImage = NULL; idx++;
    }
    frozen_stage_pending(entries, idx);
    return YES;
}
- (void)setMode:(uint64_t)m {
    if (m > 4) m = 0;
    if (mode == m && !recWindow) return;
    recWindow = NO; mode = m;
    if (m == 1) windowList = copy_windows();
    if (m == 1 || m == 3) { [self discardActiveFrozen]; hex_mac_picker_discard_frozen_images(); }
    [self syncFrozenLayers];
    for (HexPickerView *v in views) { v->hasSelection = NO; v->dragging = NO; [v setNeedsDisplay:YES]; }
    apply_hover(self, NO, 0, CGRectNull, @"");
    [self updateToolbar];
    [self mouseMovedAtAppKitPoint:[NSEvent mouseLocation]];
}
- (void)onModeButton:(NSButton *)sender { [self setMode:(uint64_t)sender.tag]; }
- (void)onMicButton:(NSButton *)sender { (void)sender; recMic = !recMic; [self updateToolbar]; }
- (void)onAudioButton:(NSButton *)sender { (void)sender; recSys = !recSys; [self updateToolbar]; }
- (void)onStartRecButton:(NSButton *)sender { (void)sender; [self confirmFullscreenRecord]; }
- (void)onTimerButton:(NSButton *)sender {
    (void)sender;
    if (completed || recWindow) return;
    if (hex_po_toggle_default_timer() > 0) { [self discardActiveFrozen]; hex_mac_picker_discard_frozen_images(); }
    else { [self syncFrozenLayers]; }
    [self updateToolbar]; [self refreshViews];
}
- (void)onOptionsButton:(NSButton *)sender { [optsMenu popupFromButton:sender]; [self mouseMovedAtAppKitPoint:[NSEvent mouseLocation]]; }
- (void)onCancelButton:(NSButton *)sender { (void)sender; [self cancel]; }
- (BOOL)present {
    if (!NSApp) return NO;
    NSArray<NSScreen *> *screens = [NSScreen screens];
    if (screens.count == 0) return NO;
    NSPoint cursorLoc = [NSEvent mouseLocation]; NSScreen *mainScreen = nil;
    for (NSScreen *s in screens) if (NSMouseInRect(cursorLoc, s.frame, NO)) { mainScreen = s; break; }
    if (!mainScreen) mainScreen = [NSScreen mainScreen] ?: screens.firstObject;
    __weak HexPickerController *weakSelf = self;
    HexPickerPanel *keyPanel = nil; HexPickerView *keyView = nil;
    for (NSScreen *s in screens) {
        NSRect f = s.frame;
        NSWindowStyleMask mask = NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel;
        HexPickerPanel *p = [[HexPickerPanel alloc] initWithContentRect:f styleMask:mask backing:NSBackingStoreBuffered defer:NO];
        // Above pop-up menus/tooltips (Hex #4076) and Annotate/recording HUD overlays (8..12), below assistive tech.
        p.opaque = NO; p.backgroundColor = NSColor.clearColor; p.hasShadow = NO; p.level = hg_capture_overlay_level(20);
        hg_overlay_apply_sharing(p);
        p.ignoresMouseEvents = NO; p.acceptsMouseMovedEvents = YES; p.hidesOnDeactivate = NO;
        p.movableByWindowBackground = NO; p.releasedWhenClosed = NO; p.animationBehavior = NSWindowAnimationBehaviorNone;
        p.becomesKeyOnlyIfNeeded = NO;
        p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorStationary |
                               NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
        HexPickerView *v = [[HexPickerView alloc] initWithFrame:NSMakeRect(0, 0, f.size.width, f.size.height) screen:s controller:self];
        HexFrozenImage *fi = frozenFrames[@(hex_sp_display_id(s))];
        if (fi && fi->image) { v->frozenImage = CGImageRetain(fi->image); v->frozenBoundsCG = fi->boundsCG; }
        p.contentView = hex_rt_make_frozen_host(v, &v->frozenLayer);
        hex_rt_sync_frozen_layer(v->frozenLayer, v->frozenImage, hex_rt_show_frozen(mode));
        p.initialFirstResponder = v;
        p.onEscape = ^{ [weakSelf cancel]; };
        p.onSpace = ^{ [weakSelf handleSpace]; };
        p.onFlags = ^(NSEventModifierFlags fl) { [weakSelf updateLoupeFromFlags:fl]; };
        p.onDismiss = ^{ [weakSelf cancel]; };
        if (!closeObservers) closeObservers = [NSMutableArray array];
        id co = [NSNotificationCenter.defaultCenter addObserverForName:NSWindowWillCloseNotification object:p queue:nil usingBlock:^(NSNotification *n) {
            (void)n; [weakSelf cancel];
        }];
        if (co) [closeObservers addObject:co];
        [panels addObject:p]; [views addObject:v];
        if ([s isEqual:mainScreen]) { keyPanel = p; keyView = v; }
    }
    frozenFrames = nil;
    showLoupe = hex_rt_loupe_from_flags([NSEvent modifierFlags]);
    flagsGlobalMon = [NSEvent addGlobalMonitorForEventsMatchingMask:NSEventMaskFlagsChanged handler:^(NSEvent *e) {
        [weakSelf updateLoupeFromFlags:e.modifierFlags];
    }];
    // Global mouse-down only fires when a click reaches another app, proving the overlay was bypassed (#4867).
    NSEventMask clickMask = NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown;
    clickGlobalMon = [NSEvent addGlobalMonitorForEventsMatchingMask:clickMask handler:^(NSEvent *e) {
        (void)e; if (!hex_po_menu_open()) [weakSelf cancel];
    }];
    appHideObs = [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationDidHideNotification object:NSApp queue:nil usingBlock:^(NSNotification *n) {
        (void)n; [weakSelf cancel];
    }];
    sessionResignObs = [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceSessionDidResignActiveNotification object:nil queue:nil usingBlock:^(NSNotification *n) {
        (void)n; [weakSelf cancel];
    }];
    if (!keyPanel) { keyPanel = panels.firstObject; keyView = views.firstObject; }
    if (!hideToolbar) {
        toolbarHost = keyView; [self buildToolbarInView:keyView]; [self updateToolbar];
    }
    // Non-activating presentation preserves open menus and tooltips (no [NSApp activate], Hex #4076).
    for (HexPickerPanel *p in panels) [p orderFrontRegardless];
    if (!picker_has_visible_panel(self)) return NO;
    if (bar) [bar enter];
    [keyPanel makeKeyWindow];
    [keyPanel makeFirstResponder:keyView];
    [self mouseMovedAtAppKitPoint:[NSEvent mouseLocation]];
    return YES;
}
- (void)handleSpace {
    if (completed) return;
    for (HexPickerView *v in views) { if (v->dragging) return; }
    if (recWindow) [self setMode:3];
    else if (mode <= 1) [self setMode:1 - mode];
    else if (mode == 3) [self confirmFullscreenRecord];
}
- (void)confirmFullscreenRecord {
    if (completed || mode != 3) return;
    for (HexPickerView *v in views) {
        if (v->dragging) return;
    }
    NSPoint loc = [NSEvent mouseLocation];
    NSScreen *target = nil;
    for (NSScreen *s in [NSScreen screens]) {
        if (NSMouseInRect(loc, s.frame, NO)) {
            target = s;
            break;
        }
    }
    if (!target) target = [NSScreen mainScreen] ?: [NSScreen screens].firstObject;
    if (!target) return;
    [self confirmWithMode:3 target:hex_sp_display_id(target) rectCG:CGRectZero];
}
- (void)confirmWithMode:(uint64_t)m target:(uint64_t)t rectCG:(CGRect)r {
    if (completed) return;
    __attribute__((objc_precise_lifetime)) HexPickerController *keep = self; (void)keep;
    completed = YES;
    uint64_t outMode = m;
    uint64_t flags = hex_picker_record_confirm(m, recWindow ? 1 : 0, recMic ? 1 : 0, recSys ? 1 : 0, &outMode);
    uint64_t armedTimer = picker_seq_current(self->openSeq) ? hex_po_commit_shot_timer() : 0u;
    BOOL staged = hex_picker_frozen_active(outMode, armedTimer) && [self stageFrozenForCommit];
    if (!staged) hex_mac_picker_discard_frozen_images();
    double r4[4] = { r.origin.x, r.origin.y, r.size.width, r.size.height };
    if (!post_result(self->openSeq, 1, outMode, t, r4, flags) && staged) hex_mac_picker_discard_frozen_images();
    teardown_main();
}
- (void)cancel {
    if (completed) return;
    __attribute__((objc_precise_lifetime)) HexPickerController *keep = self; (void)keep;
    completed = YES; hex_mac_picker_discard_frozen_images();
    double z[4] = {0.0, 0.0, 0.0, 0.0};
    post_result(self->openSeq, 2, 0, 0, z, 0); teardown_main();
}
- (void)teardown {
    NSArray<HexPickerPanel *> *old = panels; NSArray<HexPickerView *> *oldViews = views;
    panels = [NSMutableArray array]; views = [NSMutableArray array]; frozenFrames = nil; toolbarHost = nil;
    for (HexPickerView *v in oldViews) hex_rt_release_frozen(&v->frozenImage, &v->frozenLayer, YES);
    if (flagsGlobalMon) { [NSEvent removeMonitor:flagsGlobalMon]; flagsGlobalMon = nil; }
    if (clickGlobalMon) { [NSEvent removeMonitor:clickGlobalMon]; clickGlobalMon = nil; }
    if (appHideObs) { [NSNotificationCenter.defaultCenter removeObserver:appHideObs]; appHideObs = nil; }
    if (sessionResignObs) { [NSWorkspace.sharedWorkspace.notificationCenter removeObserver:sessionResignObs]; sessionResignObs = nil; }
    for (id co in closeObservers) [NSNotificationCenter.defaultCenter removeObserver:co];
    closeObservers = nil;
    for (HexPickerPanel *p in old) { p.onEscape = nil; p.onSpace = nil; p.onFlags = nil; p.onDismiss = nil; p.contentView = nil; [p orderOut:nil]; [p close]; }
    [bar drop]; bar = nil; optsMenu = nil; toolbar = nil; windowList = @[];
    [[NSCursor arrowCursor] set];
}
@end

static void teardown_main(void) {
    HexPickerController *c = g_picker; g_picker = nil;
    [c teardown]; [[NSCursor arrowCursor] set];
}
static void close_main(uint64_t close_seq) {
    if (!g_picker || g_picker->openSeq > close_seq) return;
    g_picker->completed = YES; hex_mac_picker_discard_frozen_images(); teardown_main();
}
static uint64_t open_main(uint64_t seq, uint64_t initial_mode, uint64_t rec_mic, uint64_t rec_sys,
                          BOOL hide_toolbar, NSDictionary<NSNumber *, HexFrozenImage *> *frozen) {
    @autoreleasepool {
        if (!NSApp) return 0;
        pthread_mutex_lock(&g_picker_mu);
        BOOL current = (seq == g_open_seq && seq > g_picker_close_seq);
        pthread_mutex_unlock(&g_picker_mu);
        if (!current) return 0;
        hex_mac_picker_discard_frozen_images();
        if (g_picker) { HexPickerController *old = g_picker; old->completed = YES; g_picker = nil; [old teardown]; }
        HexPickerController *ctrl = [[HexPickerController alloc] initWithMode:initial_mode mic:(rec_mic != 0) sys:(rec_sys != 0) frozen:frozen];
        ctrl->hideToolbar = hide_toolbar; ctrl->openSeq = seq; g_picker = ctrl;
        if (![ctrl present]) {
            ctrl->completed = YES; g_picker = nil; hex_mac_picker_discard_frozen_images(); [ctrl teardown];
            pthread_mutex_lock(&g_picker_mu); if (seq == g_open_seq) picker_tap_sync_locked(0u); pthread_mutex_unlock(&g_picker_mu);
            return 0;
        }
        BOOL queued_space = NO;
        pthread_mutex_lock(&g_picker_mu);
        if (seq == g_open_seq && seq > g_picker_close_seq) { picker_tap_sync_locked(2u); queued_space = (g_pending_space_seq == seq); g_pending_space_seq = 0u; }
        pthread_mutex_unlock(&g_picker_mu);
        if (queued_space && (ctrl->mode <= 1 || ctrl->mode == 3)) [ctrl handleSpace];
        return 1;
    }
}
uint64_t hex_mac_picker_open(uint64_t initial_mode, uint64_t rec_mic, uint64_t rec_sys, uint64_t freeze_screen) {
    if (!NSApp) return 0;
    static dispatch_once_t tapOnce;
    dispatch_once(&tapOnce, ^{ hex_mac_hotkey_set_picker_intercept(picker_tap_intercept); });
    uint64_t clamped_mode = initial_mode <= HEX_PICKER_MODE_RECORD_WINDOW ? initial_mode : 0;
    BOOL want_freeze = ((freeze_screen & 1u) != 0) && (clamped_mode == 0 || clamped_mode == 2 || clamped_mode == 4);
    BOOL hide_toolbar = (freeze_screen & 2u) != 0;
    pthread_mutex_lock(&g_picker_mu);
    uint64_t seq = ++g_picker_seq;
    g_open_seq = seq; g_pending_space_seq = 0u; g_open_mono_ns = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
    g_slot_status = 0; g_slot_mode = 0; g_slot_target = 0; g_slot_flags = 0;
    for (int i = 0; i < 4; i++) g_slot_rect[i] = 0.0;
    picker_tap_sync_locked(1u);
    pthread_mutex_unlock(&g_picker_mu);
    hex_po_reset_session_timer();
    hex_mac_picker_discard_frozen_images();
    if (want_freeze) {
        // Give warm ScreenCaptureKit 120 ms to freeze before covering hover tooltips; otherwise
        // present the picker immediately and attach frozen frames when they arrive (never stall 2 s).
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(120ull * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
            if (!picker_seq_current(seq) || (g_picker && g_picker->openSeq == seq)) return;
            if (!open_main(seq, clamped_mode, rec_mic, rec_sys, hide_toolbar, nil)) { double z[4] = {0}; post_result(seq, 3, 0, 0, z, 0); }
        });
        BOOL hide_icons = hex_po_hide_desktop_icons();
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{
            @autoreleasepool {
                NSDictionary<NSNumber *, HexFrozenImage *> *frozen = hex_picker_capture_frozen_displays(seq, hide_icons, picker_seq_current);
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (!picker_seq_current(seq)) return;
                    if (g_picker && g_picker->openSeq == seq) { [g_picker attachFrozen:frozen hideIcons:hide_icons]; return; }
                    NSDictionary<NSNumber *, HexFrozenImage *> *use = (hide_icons == hex_po_hide_desktop_icons()) ? frozen : nil;
                    if (!open_main(seq, clamped_mode, rec_mic, rec_sys, hide_toolbar, use)) { double z[4] = {0}; post_result(seq, 3, 0, 0, z, 0); }
                });
            }
        });
        return 1;
    }
    if (![NSThread isMainThread]) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!open_main(seq, clamped_mode, rec_mic, rec_sys, hide_toolbar, nil)) {
                double z[4] = {0};
                post_result(seq, 3, 0, 0, z, 0);
            }
        });
        return 1;
    }
    return open_main(seq, clamped_mode, rec_mic, rec_sys, hide_toolbar, nil);
}
uint64_t hex_mac_picker_close(void) {
    if (!NSApp) return 0;
    pthread_mutex_lock(&g_picker_mu);
    uint64_t seq = ++g_picker_seq;
    g_picker_close_seq = seq; g_pending_space_seq = 0u; g_open_mono_ns = 0u;
    g_slot_status = 0; g_slot_mode = 0; g_slot_target = 0; g_slot_flags = 0;
    for (int i = 0; i < 4; i++) g_slot_rect[i] = 0.0;
    picker_tap_sync_locked(0u);
    pthread_mutex_unlock(&g_picker_mu);
    hex_po_reset_session_timer();
    hex_mac_picker_discard_frozen_images();
    if (![NSThread isMainThread]) {
        dispatch_async(dispatch_get_main_queue(), ^{ close_main(seq); });
        return 1;
    }
    close_main(seq);
    return 1;
}
uint64_t hex_mac_picker_poll(uint64_t *out_words, uint64_t words_cap, double *out_rect, uint64_t rect_cap) {
    pthread_mutex_lock(&g_picker_mu);
    uint64_t status = g_slot_status;
    if (status == 0) {
        uint64_t open_ns = g_open_mono_ns;
        uint64_t st = atomic_load_explicit(&g_picker_tap_state, memory_order_acquire);
        pthread_mutex_unlock(&g_picker_mu);
        uint64_t phase = st & 3u, seq = st >> 2;
        if (phase == 1u && hex_picker_is_stale(1u, open_ns, clock_gettime_nsec_np(CLOCK_UPTIME_RAW), 0, 0, 0)) {
            cancel_pending_seq(seq);
        } else if (phase == 2u) {
            if ([NSThread isMainThread]) picker_reap_stale_main(seq);
            else { dispatch_async(dispatch_get_main_queue(), ^{ picker_reap_stale_main(seq); }); return 0; }
        } else {
            return 0;
        }
        pthread_mutex_lock(&g_picker_mu);
        status = g_slot_status;
        if (status == 0) { pthread_mutex_unlock(&g_picker_mu); return 0; }
    }
    if (out_words && words_cap >= 1) out_words[0] = g_slot_mode;
    if (out_words && words_cap >= 2) out_words[1] = g_slot_target;
    if (out_words && words_cap >= 3) out_words[2] = g_slot_flags;
    if (out_words && words_cap >= 4) out_words[3] = hex_po_take_shot_timer();
    if (out_rect && rect_cap >= 4) for (int i = 0; i < 4; i++) out_rect[i] = g_slot_rect[i];
    g_slot_status = 0;
    pthread_mutex_unlock(&g_picker_mu);
    return status;
}
