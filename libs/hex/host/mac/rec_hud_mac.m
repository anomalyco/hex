// Native macOS Screen Recording HUD (#4247, #4268, #4281) — non-activating,
// capture-excluded (NSWindowSharingNone) floating NSPanel + CoreGraphics views.
// C-ABI surface: hex_mac_rec_hud_{update,poll,set_rect,get_rect,close}.

#import "hex_host.h"
#import "rec_hud_view.h"
#define HG_PANES HexRhPanes
#include "hex_glass_panes.h"
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <dispatch/dispatch.h>
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_rec_hud(NSString *scene, BOOL dark);
#else
BOOL hex_cam_pip_active_frame(CGRect *out);
#endif
static CGRect rh_active_cam_appkit(uint64_t flags) {
#ifndef HEX_PARITY_SNAPSHOT
    CGRect f = CGRectZero;
    if ((flags & RH_FLAG_CAM_ON) && !(flags & RH_FLAG_CAM_UNAVAILABLE) && hex_cam_pip_active_frame(&f)) return f;
#else
    (void)flags;
#endif
    return CGRectZero;
}

// ---- Thread-safe action queue & shared rect/sequence state ----
#define RH_RING_CAP 64u
typedef struct { uint64_t act, arg; } RhEvent;
static pthread_mutex_t g_rh_lock = PTHREAD_MUTEX_INITIALIZER;
static RhEvent g_rh_ring[RH_RING_CAP];
static uint32_t g_rh_w = 0, g_rh_r = 0;
static uint64_t g_rh_seq = 0;
static _Atomic uint64_t g_rh_target_did = 0;
static double g_rh_rx = 0.0, g_rh_ry = 0.0, g_rh_rw = 0.0, g_rh_rh = 0.0;
static BOOL g_rh_rect_valid = NO;

void hex_rh_push_action(uint64_t act, uint64_t arg) {
    if (act == RH_ACT_NONE) return;
    pthread_mutex_lock(&g_rh_lock);
    if ((uint32_t)(g_rh_w - g_rh_r) < RH_RING_CAP) g_rh_ring[(g_rh_w++) % RH_RING_CAP] = (RhEvent){ act, arg };
    pthread_mutex_unlock(&g_rh_lock);
#ifndef HEX_PARITY_SNAPSHOT
    hex_mac_wake_ui();
#endif
}
void hex_rh_store_rect(double x, double y, double w, double h) {
    pthread_mutex_lock(&g_rh_lock);
    g_rh_rx = x; g_rh_ry = y; g_rh_rw = w; g_rh_rh = h;
    g_rh_rect_valid = (w > 0.0 && h > 0.0);
    pthread_mutex_unlock(&g_rh_lock);
}
static BOOL rh_load_rect(CGRect *out) {
    pthread_mutex_lock(&g_rh_lock);
    BOOL ok = g_rh_rect_valid;
    if (ok && out) *out = CGRectMake(g_rh_rx, g_rh_ry, g_rh_rw, g_rh_rh);
    pthread_mutex_unlock(&g_rh_lock);
    return ok;
}
static uint64_t rh_next_seq(void) { pthread_mutex_lock(&g_rh_lock); uint64_t s = ++g_rh_seq; pthread_mutex_unlock(&g_rh_lock); return s; }
static uint64_t rh_cur_seq(void) { pthread_mutex_lock(&g_rh_lock); uint64_t s = g_rh_seq; pthread_mutex_unlock(&g_rh_lock); return s; }

// ---- TSV metadata parser ----
static void rh_parse_meta_tsv(NSString *tsv, NSMutableArray<NSString *> *mics, NSInteger *micSel,
                              NSMutableArray<NSString *> *cams, NSInteger *camSel) {
    [mics removeAllObjects]; [cams removeAllObjects];
    *micSel = -1; *camSel = -1;
    if (!tsv.length) return;
    for (NSString *line in [tsv componentsSeparatedByCharactersInSet:NSCharacterSet.newlineCharacterSet]) {
        NSArray<NSString *> *cols = [line componentsSeparatedByString:@"\t"];
        if (cols.count < 2 || !cols[1].length) continue;
        BOOL sel = (cols.count >= 3 && ([cols[2] isEqualToString:@"1"] || [cols[2] isEqualToString:@"true"]));
        if ([cols[0] isEqualToString:@"mic"]) { if (sel) *micSel = (NSInteger)mics.count; [mics addObject:cols[1]]; }
        else if ([cols[0] isEqualToString:@"cam"]) { if (sel) *camSel = (NSInteger)cams.count; [cams addObject:cols[1]]; }
    }
}

// ---- Single-TU HexRhPanes wrappers ----
static const HgPaneSpec RH_PANES[RH_PANE_COUNT] = { { HG_CLEAR, HG_TINT_PILL }, { HG_FROSTED, HG_TINT_SHEET }, { HG_FROSTED, HG_TINT_SHEET } };

HexRhPanes *hex_rh_panes_make(NSRect frame, BOOL dark, void (^paint)(CGContextRef ctx, int which)) {
    return [[HexRhPanes alloc] initWithFrame:frame dark:dark count:RH_PANE_COUNT specs:RH_PANES behind:YES paint:paint];
}
void hex_rh_panes_place(HexRhPanes *panes, int i, CGRect r, CGFloat rad, NSInteger kind) {
    [panes place:i at:r radius:rad kind:kind];
}
void hex_rh_panes_redraw(HexRhPanes *panes) { [panes redraw]; }
void hex_rh_panes_redraw_in(HexRhPanes *panes, int i, CGRect r) { [panes redraw:i in:r]; }

// ---- Singleton window controller (main thread only) ----
@interface HexRecHudCtrl : NSObject
@property (nonatomic, strong) HexRecHudPanel *panel;
@property (nonatomic, strong) HexRecHudView *view;
@property (nonatomic, strong) NSTimer *animTimer;
@property (nonatomic, strong) NSTimer *confirmTimer;
@property (nonatomic, assign) double lastTick;
@property (nonatomic, assign) uint64_t lastKind;
@property (nonatomic, assign) BOOL hasSavedLiveOrigin;
@property (nonatomic, assign) NSPoint savedLiveOrigin;
@property (nonatomic, assign) NSRect lastLiveFrame;
@property (nonatomic, assign) CGRect lastCamAppKit;
@property (nonatomic, assign) uint64_t lastDisplayID;
@end

static HexRecHudCtrl *g_rh_ctrl = nil;

@implementation HexRecHudCtrl

- (void)stopTimers {
    [self.animTimer invalidate]; self.animTimer = nil;
    [self.confirmTimer invalidate]; self.confirmTimer = nil;
}

- (void)scheduleDiscardConfirm:(NSTimeInterval)delay {
    [self.confirmTimer invalidate]; self.confirmTimer = nil;
    __weak typeof(self) wself = self;
    self.confirmTimer = [NSTimer scheduledTimerWithTimeInterval:delay repeats:NO block:^(NSTimer *t) {
        (void)t;
        __strong typeof(wself) s2 = wself; if (!s2) return;
        s2.confirmTimer = nil;
        if (!s2.view || !s2.view->_st.discardConfirmLocal) return;
        if (s2.view->_st.hoverTag != RH_HIT_NONE || s2.view.dragKind != RH_DRAG_NONE) {
            [s2 scheduleDiscardConfirm:0.5]; return;
        }
        s2.view->_st.discardConfirmLocal = NO; s2.view.needsDisplay = YES;
    }];
}

- (void)ensurePanel {
    if (self.panel) return;
    HexRecHudPanel *p = [[HexRecHudPanel alloc]
        initWithContentRect:NSMakeRect(0, 0, 100, 100)
                  styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                    backing:NSBackingStoreBuffered defer:NO];
    p.opaque = NO; p.backgroundColor = NSColor.clearColor; p.hasShadow = NO;
    hg_overlay_apply_sharing(p);
    p.level = hg_capture_overlay_level(10);
    p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenAuxiliary |
                           NSWindowCollectionBehaviorTransient | NSWindowCollectionBehaviorIgnoresCycle;
    p.hidesOnDeactivate = NO; p.movable = NO; p.releasedWhenClosed = NO;

    HexRecHudView *v = [[HexRecHudView alloc] initWithFrame:p.contentView.bounds];
    v.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    __weak typeof(self) wself = self;
    v.onDiscardConfirmChanged = ^(BOOL armed) {
        __strong typeof(wself) s = wself; if (!s) return;
        if (!armed) { [s.confirmTimer invalidate]; s.confirmTimer = nil; return; }
        [s scheduleDiscardConfirm:4.0];
    };
    v.onLiveDragged = ^(NSPoint org) {
        __strong typeof(wself) s = wself; if (!s) return;
        s.hasSavedLiveOrigin = YES; s.savedLiveOrigin = org; s.lastLiveFrame = s.panel.frame;
    };
    v.onLayoutChanged = ^{
        __strong typeof(wself) s = wself;
        if (s && s.view && s.view->_st.kind == RH_KIND_SETUP) [s layoutWindow];
    };
    p.contentView = v; self.panel = p; self.view = v;
}

- (void)layoutWindow {
    if (!self.panel || !self.view) return;
    HexRecHudView *v = self.view;
    uint64_t kind = v->_st.kind;
    CGRect srCG = CGRectZero;
    BOOL hasSel = rh_load_rect(&srCG);
    CGRect selAk = hasSel ? rh_place_cg_to_appkit(srCG, rh_primary_height()) : CGRectNull;
    NSScreen *scr = rh_pick_screen(atomic_load_explicit(&g_rh_target_did, memory_order_acquire), hasSel, selAk);
    uint64_t curDid = scr ? rh_screen_did(scr) : 0u;
    if (curDid != 0u && self.lastDisplayID != 0u && curDid != self.lastDisplayID) {
        self.hasSavedLiveOrigin = NO; self.lastLiveFrame = NSZeroRect;
    }
    self.lastDisplayID = curDid;
    NSRect sf = scr ? scr.frame : NSMakeRect(0, 0, 1440, 900);
    NSRect vf = scr ? scr.visibleFrame : sf;
    CGRect vis = rh_place_local_visible_appkit(sf, vf);
    if (v.dragKind == RH_DRAG_NONE) {
        v->_st.hasSelRect = hasSel;
        v->_st.selRect = hasSel ? rh_place_appkit_to_local(selAk, sf) : CGRectZero;
    }
    CGRect target = CGRectNull;
    if (!(hasSel && v->_st.mode != RH_MODE_SCREEN && rh_place_local_target_appkit(sf, selAk, &target))) target = CGRectNull;
    CGRect camAk = rh_active_cam_appkit(v->_st.flags), camLocal = CGRectNull;
    self.lastCamAppKit = camAk;
    v->_st.hasCamRect = rh_place_local_target_appkit(sf, camAk, &camLocal);
    v->_st.camRect = v->_st.hasCamRect ? camLocal : CGRectZero;
    if (!v->_st.hasCamRect) camLocal = CGRectNull;
    v->_st.visibleRect = vis; v->_st.hasVisibleRect = YES; v->_useCustomPanelOrigin = NO;
    NSRect frame = sf;

    if (kind == RH_KIND_LIVE) {
        frame = rh_place_live_window(sf, vf, CGSizeMake(RH_LIVE_W, RH_LIVE_CELL), target, camLocal,
                                     RH_LIVE_EDGE, RH_SHADOW_PAD_X, RH_SHADOW_PAD_TOP, RH_SHADOW_PAD_BOT,
                                     self.hasSavedLiveOrigin, self.savedLiveOrigin);
        self.lastLiveFrame = frame;
        self.panel.ignoresMouseEvents = NO; self.panel.allowKey = NO;
    } else if (kind == RH_KIND_PROCESSING) {
        NSRect liveRef = !NSIsEmptyRect(self.lastLiveFrame) ? self.lastLiveFrame
            : rh_place_live_window(sf, vf, CGSizeMake(RH_LIVE_W, RH_LIVE_CELL), target, camLocal,
                                   RH_LIVE_EDGE, RH_SHADOW_PAD_X, RH_SHADOW_PAD_TOP, RH_SHADOW_PAD_BOT,
                                   self.hasSavedLiveOrigin, self.savedLiveOrigin);
        frame = rh_place_processing_window(sf, vf, liveRef, rh_processing_width(), RH_LIVE_CELL,
                                           RH_LIVE_EDGE, RH_SHADOW_PAD_X, RH_SHADOW_PAD_TOP, RH_SHADOW_PAD_BOT);
        self.panel.ignoresMouseEvents = YES; self.panel.allowKey = NO;
    } else if (kind == RH_KIND_SETUP) {
        CGRect placed = rh_setup_placement_for(CGRectMake(0, 0, NSWidth(sf), NSHeight(sf)), vis, &v->_st, NO);
        placed.origin = CGPointMake(round(placed.origin.x), round(placed.origin.y));
        CGRect menu = (v->_st.openMenu != RH_MENU_NONE)
            ? rh_menu_rect(&v->_st, vis, placed, [v menuLabelsFor:v->_st.openMenu checked:NULL].count) : CGRectNull;
        CGRect winLocal = CGRectZero;
        frame = rh_place_setup_window(sf, placed, menu, RH_SHADOW_PAD_X, RH_SHADOW_PAD_TOP, RH_SHADOW_PAD_BOT,
                                      &v->_customPanelOrigin, &winLocal);
        v->_useCustomPanelOrigin = YES;
        v->_st.visibleRect = CGRectOffset(vis, -winLocal.origin.x, -winLocal.origin.y);
        self.panel.ignoresMouseEvents = NO; self.panel.allowKey = YES;
    } else {
        frame = sf; self.panel.ignoresMouseEvents = NO; self.panel.allowKey = YES;
    }
    [self.panel setFrame:frame display:NO];
    v.frame = NSMakeRect(0, 0, NSWidth(frame), NSHeight(frame));
}

- (void)applyKind:(uint64_t)kind mode:(uint64_t)mode flags:(uint64_t)flags elapsed:(uint64_t)elapsedMs
              fps:(uint64_t)fps maxH:(uint64_t)maxH mic:(float)mic sys:(float)sys meta:(NSString *)meta {
    if (kind == RH_KIND_HIDDEN || !NSApp) { [self dismiss]; return; }
    [self ensurePanel];
    HexRecHudView *v = self.view;
    BOOL kindChanged = (self.lastKind != kind), modeChanged = (v->_st.mode != mode);
    v->_st.kind = kind; v->_st.mode = mode; v->_st.flags = flags;
    v->_st.elapsedMs = elapsedMs; v->_st.fps = fps ? fps : 60u; v->_st.maxHeight = maxH;
    // The recorder reports peaks at 2.5 times; speech peaks a little over three times its RMS.
    hg_meter_feed(&v->_st.mic, mic / 8.0); hg_meter_feed(&v->_st.sys, sys / 8.0);
    v->_st.reducedMotion = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    if (meta.length) {
        NSInteger ms = -1, cs = -1;
        rh_parse_meta_tsv(meta, v.mics, &ms, v.cams, &cs);
        v.micSelIdx = ms; v.camSelIdx = cs;
    }
    if (kind != RH_KIND_LIVE) { v->_st.discardConfirmLocal = NO; [self.confirmTimer invalidate]; self.confirmTimer = nil; }
    if (kind != RH_KIND_SETUP && kind != RH_KIND_SELECTION) { v->_st.openMenu = RH_MENU_NONE; v->_st.optionsPage = RH_PAGE_ROOT; }
    if ((flags & RH_FLAG_CAM_UNAVAILABLE) && v->_st.openMenu == RH_MENU_CAM) v->_st.openMenu = RH_MENU_NONE;
    if (kind == RH_KIND_LIVE && self.lastKind != RH_KIND_LIVE && self.lastKind != RH_KIND_PROCESSING) { self.hasSavedLiveOrigin = NO; self.lastLiveFrame = NSZeroRect; }
    if (kindChanged) v->_st.now = 0.0;
    BOOL moves = kind == RH_KIND_PROCESSING || kind == RH_KIND_LIVE || kind == RH_KIND_SELECTION;
    if (moves && !self.animTimer) {
        self.lastTick = CACurrentMediaTime();
        __weak typeof(self) wself = self;
        self.animTimer = [NSTimer timerWithTimeInterval:(v->_st.reducedMotion ? 0.125 : 1.0 / 60.0) repeats:YES block:^(NSTimer *t) {
            (void)t; __strong typeof(wself) s = wself;
            if (!s.view) return;
            double now = CACurrentMediaTime();
            [s.view tick:now - s.lastTick];
            s.lastTick = now;
        }];
        [NSRunLoop.mainRunLoop addTimer:self.animTimer forMode:NSRunLoopCommonModes];
    } else if (!moves && self.animTimer) {
        [self.animTimer invalidate]; self.animTimer = nil;
    }
    self.lastKind = kind;
    if (kindChanged || modeChanged || !CGRectEqualToRect(rh_active_cam_appkit(flags), self.lastCamAppKit)) [self layoutWindow];
    [self.panel orderFrontRegardless];
    if (kindChanged && (kind == RH_KIND_SETUP || kind == RH_KIND_SELECTION || kind == RH_KIND_PROMPT)) {
        [self.panel makeKeyWindow];
        [self.panel makeFirstResponder:v];
    }
    v.needsDisplay = YES;
}

- (void)dismiss {
    [self stopTimers]; self.lastKind = RH_KIND_HIDDEN; self.hasSavedLiveOrigin = NO; self.lastLiveFrame = NSZeroRect; self.lastCamAppKit = CGRectZero; self.lastDisplayID = 0;
    if (self.view) {
        self.view->_st.kind = RH_KIND_HIDDEN; self.view->_st.openMenu = RH_MENU_NONE;
        self.view->_st.discardConfirmLocal = NO;
    }
    [self.panel orderOut:nil];
}

@end

// ---- C-ABI entry points ----
uint64_t hex_mac_rec_hud_update(uint64_t kind, uint64_t mode, uint64_t flags, uint64_t elapsed_ms,
                                uint64_t fps, uint64_t max_height, float mic_level, float sys_level,
                                const uint8_t *meta_tsv, uint64_t meta_len) {
#ifndef HEX_PARITY_SNAPSHOT
    @autoreleasepool {
        id camDesc = [[NSBundle mainBundle] objectForInfoDictionaryKey:@"NSCameraUsageDescription"];
        if (!([camDesc isKindOfClass:[NSString class]] && [(NSString *)camDesc length] > 0)) flags |= RH_FLAG_CAM_UNAVAILABLE;
    }
#endif
    NSString *meta = @"";
    if (meta_tsv && meta_len > 0) {
        NSUInteger n = (meta_len > 65536u) ? 65536u : (NSUInteger)meta_len;
        meta = [[NSString alloc] initWithBytes:meta_tsv length:n encoding:NSUTF8StringEncoding] ?: @"";
    }
    uint64_t seq = rh_next_seq();
    dispatch_async(dispatch_get_main_queue(), ^{
        if (seq != rh_cur_seq()) return;
        if (!g_rh_ctrl) g_rh_ctrl = [[HexRecHudCtrl alloc] init];
        [g_rh_ctrl applyKind:kind mode:mode flags:flags elapsed:elapsed_ms
                         fps:fps maxH:max_height mic:mic_level sys:sys_level meta:meta];
    });
    return 1;
}

uint64_t hex_mac_rec_hud_poll(uint64_t *out_words, uint64_t cap) {
    if (!out_words || cap < 2) return 0;
    pthread_mutex_lock(&g_rh_lock);
    if (g_rh_w == g_rh_r) { pthread_mutex_unlock(&g_rh_lock); return 0; }
    RhEvent ev = g_rh_ring[(g_rh_r++) % RH_RING_CAP];
    pthread_mutex_unlock(&g_rh_lock);
    out_words[0] = ev.act; out_words[1] = ev.arg;
    return 2;
}

uint64_t hex_mac_rec_hud_set_rect(double x, double y, double w, double h) {
    if (!isfinite(x) || !isfinite(y) || !isfinite(w) || !isfinite(h) || w < 0.0 || h < 0.0) return 0;
    hex_rh_store_rect(x, y, w, h);
    dispatch_async(dispatch_get_main_queue(), ^{
        if (g_rh_ctrl && g_rh_ctrl.panel && g_rh_ctrl.view && g_rh_ctrl.view->_st.kind != RH_KIND_HIDDEN) {
            [g_rh_ctrl layoutWindow];
            g_rh_ctrl.view.needsDisplay = YES;
        }
    });
    return 1;
}

uint64_t hex_mac_rec_hud_get_rect(double *out_xywh, uint64_t cap) {
    if (!out_xywh || cap < 4) return 0;
    pthread_mutex_lock(&g_rh_lock);
    if (!g_rh_rect_valid) { pthread_mutex_unlock(&g_rh_lock); return 0; }
    out_xywh[0] = g_rh_rx; out_xywh[1] = g_rh_ry; out_xywh[2] = g_rh_rw; out_xywh[3] = g_rh_rh;
    pthread_mutex_unlock(&g_rh_lock);
    return 1;
}

uint64_t hex_mac_rec_hud_set_display(uint64_t did) {
    atomic_store_explicit(&g_rh_target_did, did, memory_order_release);
    dispatch_async(dispatch_get_main_queue(), ^{
        if (g_rh_ctrl && g_rh_ctrl.panel && g_rh_ctrl.view && g_rh_ctrl.view->_st.kind != RH_KIND_HIDDEN) {
            [g_rh_ctrl layoutWindow];
        }
    });
    return 1;
}

uint64_t hex_mac_rec_hud_close(void) {
    uint64_t seq = rh_next_seq();
    dispatch_async(dispatch_get_main_queue(), ^{
        if (seq != rh_cur_seq()) return;
        if (g_rh_ctrl) [g_rh_ctrl dismiss];
    });
    return 1;
}

// ---- Offscreen snapshot entry point (matches Hex `hud/golden_tests.rs` at 2x) ----
#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_rec_hud(NSString *scene, BOOL dark) {
    NSString *sc = scene ?: @"setup";
    CGFloat w = RH_SETUP_W + 48.0, h = RH_SETUP_H + 48.0;
    if ([sc isEqualToString:@"options"] || [sc isEqualToString:@"camera_frame"]) { w = RH_SETUP_W + RH_MENU_GAP + RH_OPT_W + 48.0; h = RH_OPT_H_TOTAL + 48.0; }
    else if ([sc isEqualToString:@"mic_menu"] || [sc isEqualToString:@"camera_menu"]) { w = RH_SETUP_W + RH_MENU_GAP + RH_DEV_W + 48.0; h = RH_SETUP_H + 48.0; }
    else if ([sc isEqualToString:@"prompt"] || [sc isEqualToString:@"selection"]) { w = 480.0; h = 360.0; }
    else if ([sc isEqualToString:@"live"] || [sc isEqualToString:@"discard"]) { w = 434.0; h = 124.0; }
    else if ([sc isEqualToString:@"processing"]) { w = 400.0; h = 124.0; }

    HexRecHudView *v = [[HexRecHudView alloc] initWithFrame:NSMakeRect(0, 0, w, h)];
    v->_forceDarkSet = YES; v->_forceDark = dark;
    v->_st.snapshotMode = YES; v->_st.fps = 60; v->_st.reducedMotion = YES;
    v->_st.flags = RH_FLAG_MIC_ON | RH_FLAG_RECORD_2X | (1ull << RH_FLAG_QUALITY_SHIFT) | RH_FLAG_SHOW_KEYS_TILE;
    for (int i = 0; i < 90; i++) { // someone talking over quiet music
        hg_meter_feed(&v->_st.mic, 0.05 * (0.55 + 0.45 * sin(i * 0.31))); hg_meter_feed(&v->_st.sys, 0.006 * (0.6 + 0.4 * sin(i * 0.17)));
        hg_meter_step(&v->_st.mic, 1.0 / 60.0); hg_meter_step(&v->_st.sys, 1.0 / 60.0);
    }
    v.appearance = [NSAppearance appearanceNamed:(dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua)];
    v.layer.contentsScale = 2.0; v.layer.opaque = YES;

    if ([sc isEqualToString:@"prompt"]) {
        v->_st.kind = RH_KIND_PROMPT;
    } else if ([sc isEqualToString:@"selection"]) {
        v->_st.kind = RH_KIND_SELECTION; v->_st.flags |= RH_FLAG_SYS_ON;
        v->_st.selRect = CGRectMake(40.0, 32.0, 400.0, 260.0);
        v->_st.hasSelRect = YES; v->_st.hideSetupInSelection = YES;
    } else if ([sc isEqualToString:@"setup"] || [sc isEqualToString:@"setup_2row"]) {
        v->_st.kind = RH_KIND_SETUP;
        if ([sc isEqualToString:@"setup_2row"]) v->_st.flags &= ~RH_FLAG_SHOW_KEYS_TILE;
        v->_useCustomPanelOrigin = YES; v->_customPanelOrigin = CGPointMake(24.0, 24.0);
    } else if ([sc isEqualToString:@"options"] || [sc isEqualToString:@"camera_frame"]) {
        v->_st.kind = RH_KIND_SETUP; v->_st.flags &= ~RH_FLAG_SHOW_KEYS_TILE;
        v->_useCustomPanelOrigin = YES; v->_customPanelOrigin = CGPointMake(24.0, 24.0);
        v->_st.openMenu = RH_MENU_OPTIONS;
        if ([sc isEqualToString:@"camera_frame"]) { v->_st.optionsPage = RH_PAGE_CAM_FRAME; v->_st.focusTag = RH_HIT_MENU_ITEM_BASE; }
    } else if ([sc isEqualToString:@"mic_menu"]) {
        v->_st.kind = RH_KIND_SETUP; v->_st.flags |= RH_FLAG_CAM_UNAVAILABLE;
        v->_useCustomPanelOrigin = YES; v->_customPanelOrigin = CGPointMake(24.0, 24.0);
        v->_st.openMenu = RH_MENU_MIC; v->_st.menuAnchorLocalY = RH_TILE_Y;
        [v.mics addObject:@"Studio microphone"]; v.micSelIdx = 0;
    } else if ([sc isEqualToString:@"camera_menu"]) {
        v->_st.kind = RH_KIND_SETUP; v->_st.flags |= RH_FLAG_CAM_ON;
        v->_useCustomPanelOrigin = YES; v->_customPanelOrigin = CGPointMake(24.0, 24.0);
        v->_st.openMenu = RH_MENU_CAM; v->_st.menuAnchorLocalY = RH_TILE_Y;
        [v.cams addObjectsFromArray:@[@"Built-in camera", @"Studio camera"]]; v.camSelIdx = 1;
    } else if ([sc isEqualToString:@"live"] || [sc isEqualToString:@"discard"]) {
        v->_st.kind = RH_KIND_LIVE; v->_st.flags |= RH_FLAG_CAM_ON;
        if ([sc isEqualToString:@"discard"]) v->_st.flags |= RH_FLAG_DISCARD_CONFIRM;
        v->_st.elapsedMs = 83000;
        v->_useCustomBarOrigin = YES; v->_customBarOrigin = CGPointMake(27.0, 26.0);
    } else if ([sc isEqualToString:@"processing"]) {
        v->_st.kind = RH_KIND_PROCESSING;
        v->_useCustomProcPos = YES; v->_customProcMidTop = CGPointMake(200.0, 26.0);
    }
    v.needsDisplay = YES;
    return v;
}
#endif
