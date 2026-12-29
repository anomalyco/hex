// Native macOS Screen Recording HUD (#4247, #4268, #4281) — non-activating,
// capture-excluded (NSWindowSharingNone) floating NSPanel + CoreGraphics views.
// C-ABI surface: hex_mac_rec_hud_{update,poll,set_rect,get_rect,close}.

#import "hex_host.h"
#import "rec_hud_menus.h"
#import "rec_hud_views.h"
#import <AVFoundation/AVFoundation.h>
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

static void rh_push_action(uint64_t act, uint64_t arg) {
    if (act == RH_ACT_NONE) return;
    pthread_mutex_lock(&g_rh_lock);
    if ((uint32_t)(g_rh_w - g_rh_r) < RH_RING_CAP) g_rh_ring[(g_rh_w++) % RH_RING_CAP] = (RhEvent){ act, arg };
    pthread_mutex_unlock(&g_rh_lock);
#ifndef HEX_PARITY_SNAPSHOT
    hex_mac_wake_ui();
#endif
}
static void rh_store_rect(double x, double y, double w, double h) {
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

// ---- Non-prompting camera discovery & TSV metadata parser ----
static NSArray<NSString *> *rh_discover_cameras_no_prompt(void) {
    AVAuthorizationStatus st = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
    if (st == AVAuthorizationStatusDenied || st == AVAuthorizationStatusRestricted) return @[];
    NSMutableArray<AVCaptureDeviceType> *types = [NSMutableArray arrayWithObject:AVCaptureDeviceTypeBuiltInWideAngleCamera];
#if defined(__MAC_14_0)
    if (@available(macOS 14.0, *)) [types addObject:AVCaptureDeviceTypeExternal];
#endif
    AVCaptureDeviceDiscoverySession *sess = [AVCaptureDeviceDiscoverySession
        discoverySessionWithDeviceTypes:types mediaType:AVMediaTypeVideo position:AVCaptureDevicePositionUnspecified];
    NSMutableArray<NSString *> *names = [NSMutableArray array];
    for (AVCaptureDevice *d in sess.devices) {
        NSString *n = [d.localizedName stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        if (n.length && ![names containsObject:n]) [names addObject:n];
    }
    return names;
}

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

// ---- Non-activating floating panel ----
@interface HexRecHudPanel : NSPanel
@property (nonatomic, assign) BOOL allowKey;
@end
@implementation HexRecHudPanel
- (BOOL)canBecomeKeyWindow { return self.allowKey; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

// ---- Interactive HUD view (isFlipped = YES) ----
typedef enum { RH_DRAG_NONE = 0, RH_DRAG_WINDOW, RH_DRAG_SEL_NEW, RH_DRAG_SEL_MOVE, RH_DRAG_SEL_RESIZE } RhDragKind;

enum { RH_PANE_PILL = 0, RH_PANE_CARD, RH_PANE_MENU, RH_PANE_COUNT };
static const HgPaneSpec RH_PANES[RH_PANE_COUNT] = { { HG_CLEAR, HG_TINT_PILL }, { HG_FROSTED, HG_TINT_SHEET }, { HG_FROSTED, HG_TINT_SHEET } };

@interface HexRecHudView : NSView {
@public
    RhState _st;
    RhHitList _hits;
    CGRect _at[RH_PANE_COUNT];
    NSArray<NSString *> *_rows; // the open device menu
    NSInteger _rowOn;
    BOOL _forceDarkSet, _forceDark;
    BOOL _useCustomBarOrigin, _useCustomPanelOrigin, _useCustomProcPos;
    CGPoint _customBarOrigin, _customPanelOrigin, _customProcMidTop;
}
@property (nonatomic, strong) HexRhPanes *panes;
@property (nonatomic, strong) NSMutableArray<NSString *> *mics;
@property (nonatomic, strong) NSMutableArray<NSString *> *cams;
@property (nonatomic, assign) NSInteger micSelIdx, camSelIdx;
@property (nonatomic, strong) NSTrackingArea *trackArea;
@property (nonatomic, assign) RhDragKind dragKind;
@property (nonatomic, assign) int resizeDx, resizeDy;
@property (nonatomic, assign) CGPoint dragStartPt;
@property (nonatomic, assign) NSPoint dragStartScreenPt;
@property (nonatomic, assign) NSRect dragStartWinFrame;
@property (nonatomic, assign) CGRect dragStartSel;
@property (nonatomic, assign) BOOL dragMoved;
@property (nonatomic, copy) void (^onDiscardConfirmChanged)(BOOL armed);
@property (nonatomic, copy) void (^onLiveDragged)(NSPoint newOrigin);
@property (nonatomic, copy) void (^onLayoutChanged)(void);
@end

@implementation HexRecHudView

- (instancetype)initWithFrame:(NSRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        _mics = [NSMutableArray array]; _cams = [NSMutableArray array];
        _micSelIdx = -1; _camSelIdx = -1;
        self.wantsLayer = YES; self.layer.opaque = NO; self.layer.backgroundColor = nil;
    }
    return self;
}
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { (void)event; return YES; }

// As dark as the capture toolbar that opens it and the Annotate island beside it, whatever the Mac's appearance:
// it floats over whatever is being recorded.
- (BOOL)isDarkEffective { return !_forceDarkSet || _forceDark; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_st.snapshotMode) return;
    if (self.trackArea) [self removeTrackingArea:self.trackArea];
    NSTrackingAreaOptions o = NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect;
    self.trackArea = [[NSTrackingArea alloc] initWithRect:self.bounds options:o owner:self userInfo:nil];
    [self addTrackingArea:self.trackArea];
}

- (CGRect)currentPanelRect {
    if (_useCustomPanelOrigin) return CGRectMake(_customPanelOrigin.x, _customPanelOrigin.y, RH_SETUP_W, RH_SETUP_H);
    if (_st.kind == RH_KIND_SETUP) return CGRectMake(RH_SHADOW_PAD_X, RH_SHADOW_PAD_TOP + RH_OPT_RISE, RH_SETUP_W, RH_SETUP_H);
    CGRect r = rh_setup_placement_for(self.bounds, rh_state_visible(&_st, self.bounds), &_st, YES);
    return CGRectMake(round(r.origin.x), round(r.origin.y), r.size.width, r.size.height);
}

- (CGRect)currentLiveRect {
    if (_useCustomBarOrigin) return CGRectMake(_customBarOrigin.x, _customBarOrigin.y, RH_LIVE_W, RH_LIVE_CELL);
    return CGRectMake(RH_SHADOW_PAD_X, RH_SHADOW_PAD_TOP, RH_LIVE_W, RH_LIVE_CELL);
}

- (NSArray<NSString *> *)menuLabelsFor:(int)menuKind checked:(NSInteger *)outChecked {
    NSMutableArray<NSString *> *rows = [NSMutableArray array];
    if (menuKind == RH_MENU_MIC) {
        BOOL on = (_st.flags & RH_FLAG_MIC_ON) != 0;
        [rows addObjectsFromArray:@[@"None", @"Same as dictation"]];
        [rows addObjectsFromArray:self.mics];
        if (outChecked) *outChecked = !on ? 0 : (self.micSelIdx >= 0 ? (2 + self.micSelIdx) : 1);
    } else if (menuKind == RH_MENU_CAM) {
        BOOL unavail = (_st.flags & RH_FLAG_CAM_UNAVAILABLE) != 0;
        BOOL on = !unavail && (_st.flags & RH_FLAG_CAM_ON) != 0;
        [rows addObject:@"Camera off"];
        if (!unavail) {
            [rows addObject:@"Default camera"];
            NSArray<NSString *> *src = self.cams.count ? self.cams : (_st.snapshotMode ? @[] : rh_discover_cameras_no_prompt());
            [rows addObjectsFromArray:src];
        }
        if (outChecked) *outChecked = !on ? 0 : (self.camSelIdx >= 0 ? (2 + self.camSelIdx) : 1);
    } else if (outChecked) {
        *outChecked = -1;
    }
    return rows;
}

// Where everything is and what a click there does. Nothing is painted.
- (void)plan {
    _st.dark = [self isDarkEffective];
    _hits.count = 0;
    memset(_at, 0, sizeof(_at));
    CGRect card = CGRectZero;
    if (_st.kind == RH_KIND_PROMPT && ![self choosing]) _at[RH_PANE_PILL] = rh_prompt_rect(self.bounds);
    else if (_st.kind == RH_KIND_SETUP || (_st.kind == RH_KIND_SELECTION && !_st.hideSetupInSelection && self.dragKind == RH_DRAG_NONE)) card = [self currentPanelRect];
    else if (_st.kind == RH_KIND_LIVE) _at[RH_PANE_PILL] = [self currentLiveRect];
    else if (_st.kind == RH_KIND_PROCESSING) {
        CGFloat pw = rh_processing_width();
        _at[RH_PANE_PILL] = _useCustomProcPos ? CGRectMake(round(_customProcMidTop.x - pw * 0.5), _customProcMidTop.y, pw, RH_LIVE_CELL)
                                              : CGRectMake(RH_SHADOW_PAD_X, RH_SHADOW_PAD_TOP, pw, RH_LIVE_CELL);
    }
    _at[RH_PANE_CARD] = card;
    if (!CGRectIsEmpty(card) && _st.openMenu != RH_MENU_NONE) {
        _rowOn = -1;
        _rows = [self menuLabelsFor:_st.openMenu checked:&_rowOn];
        _at[RH_PANE_MENU] = rh_menu_rect(&_st, rh_state_visible(&_st, self.bounds), card, _rows.count);
    }
    for (int i = 0; i < RH_PANE_COUNT; i++) if (!CGRectIsEmpty(_at[i])) [self paint:NULL pane:i];
}
- (BOOL)choosing { return self.dragKind == RH_DRAG_SEL_NEW && _st.selRect.size.width > 1.0 && _st.selRect.size.height > 1.0; }
- (CGFloat)radius:(int)pane { return pane == RH_PANE_CARD ? RH_SETUP_R : pane == RH_PANE_MENU ? HG_POP_R : _at[pane].size.height * 0.5; }
- (void)paint:(CGContextRef)ctx pane:(int)pane {
    RhHitList *hits = ctx ? NULL : &_hits;
    CGRect r = _at[pane];
    if (pane == RH_PANE_CARD) rh_draw_setup_panel(ctx, r, &_st, hits);
    else if (pane == RH_PANE_MENU) rh_draw_menu(ctx, r, &_st, _rows, _rowOn, hits);
    else if (_st.kind == RH_KIND_PROMPT) rh_draw_prompt(ctx, r, &_st);
    else if (_st.kind == RH_KIND_LIVE) rh_draw_live_bar(ctx, r, &_st, hits);
    else if (_st.kind == RH_KIND_PROCESSING) rh_draw_processing_pill(ctx, r, &_st);
}
- (void)viewWillDraw {
    [super viewWillDraw];
    [self plan];
    if (_st.snapshotMode) return;
    if (!self.panes) {
        __weak HexRecHudView *ws = self;
        self.panes = [[HexRhPanes alloc] initWithFrame:self.bounds dark:_st.dark count:RH_PANE_COUNT specs:RH_PANES behind:YES paint:^(CGContextRef ctx, int which) {
            [ws paint:ctx pane:which];
        }];
        [self addSubview:self.panes];
    }
    const NSInteger kinds[RH_PANE_COUNT] = { (NSInteger)_st.kind, RH_KIND_SETUP, _st.openMenu * 10 + _st.optionsPage };
    for (int i = 0; i < RH_PANE_COUNT; i++) [self.panes place:i at:_at[i] radius:[self radius:i] kind:kinds[i]];
    [self.panes redraw];
}
- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    if (!ctx) return;
    BOOL area = _st.kind == RH_KIND_SELECTION || (_st.kind == RH_KIND_PROMPT && [self choosing]);
    if (area) rh_draw_selection(ctx, self.bounds, &_st, _at[RH_PANE_CARD]);
    else if (_st.kind == RH_KIND_PROMPT) rh_draw_shade(ctx, self.bounds, CGRectZero);
    if (!_st.snapshotMode) return;
    for (int i = 0; i < RH_PANE_COUNT; i++) { // a picture has no screen behind it to bend
        if (CGRectIsEmpty(_at[i])) continue;
        hg_draw_sheet(ctx, _at[i], [self radius:i], _st.dark);
        [self paint:ctx pane:i];
    }
}
// Moves on what is moving, and redraws only that. Nothing is drawn while no one is speaking.
- (void)tick:(double)dt {
    _st.now += dt;
    if (_st.kind == RH_KIND_PROCESSING) { [self.panes redraw:RH_PANE_PILL in:_at[RH_PANE_PILL]]; return; }
    BOOL mic = hg_meter_step(&_st.mic, dt), sys = hg_meter_step(&_st.sys, dt);
    if (!mic && !sys) return;
    if (_st.kind == RH_KIND_SELECTION) self.needsDisplay = YES;
    else if (_st.kind == RH_KIND_LIVE && !rh_live_confirming(&_st)) [self.panes redraw:RH_PANE_PILL in:rh_live_meter_rect(_at[RH_PANE_PILL])];
}
- (void)updateHoverAt:(CGPoint)pt {
    int tag = rh_hits_test(&_hits, pt);
    if (tag == RH_HIT_PANEL_SHELL || tag == RH_HIT_MENU_SHELL) tag = RH_HIT_NONE;
    if (tag != _st.hoverTag) { _st.hoverTag = tag; self.needsDisplay = YES; }
    if (tag == RH_HIT_LIVE_GRIP) [[NSCursor openHandCursor] set];
    else if (rh_hits_is_pointer(&_hits, tag)) [[NSCursor pointingHandCursor] set];
    else if (_st.kind == RH_KIND_PROMPT || (_st.kind == RH_KIND_SELECTION && _st.mode == RH_MODE_AREA && tag == RH_HIT_NONE)) [[NSCursor crosshairCursor] set];
    else [[NSCursor arrowCursor] set];
}
- (void)mouseMoved:(NSEvent *)e { [self updateHoverAt:[self convertPoint:e.locationInWindow fromView:nil]]; }
- (void)mouseExited:(NSEvent *)e {
    (void)e;
    if (_st.hoverTag != RH_HIT_NONE) { _st.hoverTag = RH_HIT_NONE; self.needsDisplay = YES; }
    if (_st.discardConfirmLocal && self.dragKind == RH_DRAG_NONE && self.onDiscardConfirmChanged) self.onDiscardConfirmChanged(YES);
}

- (void)keyDown:(NSEvent *)event {
    if (event.keyCode == 53) { // Escape
        if (_st.openMenu != RH_MENU_NONE) {
            if (_st.optionsPage != RH_PAGE_ROOT) _st.optionsPage = RH_PAGE_ROOT;
            else _st.openMenu = RH_MENU_NONE;
            self.needsDisplay = YES; return;
        }
        rh_push_action(RH_ACT_CANCEL, 0);
    } else if ((event.keyCode == 36 || event.keyCode == 76) && _st.openMenu == RH_MENU_NONE) {
        if (_st.kind == RH_KIND_SETUP || _st.kind == RH_KIND_SELECTION) rh_push_action(RH_ACT_START_RECORD, 0);
    } else if (event.keyCode == 49 && _st.kind == RH_KIND_PROMPT) {
        _st.mode = RH_MODE_SCREEN; rh_push_action(RH_ACT_SET_MODE, RH_MODE_SCREEN);
    }
}

- (void)toggleMenu:(int)kind anchorY:(CGFloat)ay {
    _st.openMenu = (_st.openMenu == kind) ? RH_MENU_NONE : kind;
    _st.optionsPage = RH_PAGE_ROOT; _st.menuAnchorLocalY = ay; _st.focusTag = RH_HIT_NONE;
    if (self.onLayoutChanged) self.onLayoutChanged();
    self.needsDisplay = YES;
}

- (void)handleMenuClick:(int)idx {
    _st.pressedTag = RH_HIT_NONE;
    if (_st.openMenu == RH_MENU_MIC || _st.openMenu == RH_MENU_CAM) {
        BOOL isCam = (_st.openMenu == RH_MENU_CAM);
        uint64_t bit = isCam ? RH_FLAG_CAM_ON : RH_FLAG_MIC_ON;
        uint64_t tog = isCam ? RH_ACT_TOGGLE_CAM : RH_ACT_TOGGLE_MIC;
        uint64_t sel = isCam ? RH_ACT_SELECT_CAM : RH_ACT_SELECT_MIC;
        if (idx == 0) {
            if (_st.flags & bit) { _st.flags &= ~bit; rh_push_action(tog, 0); }
        } else if (!isCam || !(_st.flags & RH_FLAG_CAM_UNAVAILABLE)) {
            if (isCam) self.camSelIdx = (idx == 1) ? -1 : (idx - 2);
            else self.micSelIdx = (idx == 1) ? -1 : (idx - 2);
            rh_push_action(sel, (uint64_t)(idx - 1));
            if (!(_st.flags & bit)) { _st.flags |= bit; rh_push_action(tog, 0); }
        }
        _st.openMenu = RH_MENU_NONE;
    } else if (_st.openMenu == RH_MENU_OPTIONS && _st.optionsPage == RH_PAGE_ROOT) {
        if (idx == 0) { _st.flags ^= RH_FLAG_RECORD_2X; rh_push_action(RH_ACT_TOGGLE_2X, 0); }
        else if (idx >= 1 && idx <= 5) _st.optionsPage = RH_PAGE_SIZE + (idx - 1);
        else if (idx == 6) { _st.flags ^= RH_FLAG_CLICKS_ON; rh_push_action(RH_ACT_TOGGLE_CLICKS, 0); }
        else if (idx == 7) { _st.flags ^= RH_FLAG_KEYS_ON; rh_push_action(RH_ACT_TOGGLE_KEYS, 0); }
        else if (idx == 8) {
            _st.fps = 60; _st.maxHeight = 0;
            _st.flags = (_st.flags & ~(RH_FLAG_HEVC | RH_FLAG_CLICKS_ON | RH_FLAG_KEYS_ON | RH_FLAG_QUALITY_MASK | RH_FLAG_CAM_FRAME_MASK))
                        | RH_FLAG_RECORD_2X | (1ull << RH_FLAG_QUALITY_SHIFT) | RH_FLAG_SHOW_KEYS_TILE;
            rh_push_action(RH_ACT_RESTORE_DEFAULTS, 0);
        } else if (idx == 9) _st.openMenu = RH_MENU_NONE;
    } else if (_st.openMenu == RH_MENU_OPTIONS) {
        int p = _st.optionsPage, c = idx - 1;
        if (c >= 0) {
            if (p == RH_PAGE_SIZE && c < 4) { static const uint64_t kH[4] = {0,1440,1080,720}; _st.maxHeight = kH[c]; rh_push_action(RH_ACT_SET_MAX_H, kH[c]); }
            else if (p == RH_PAGE_RATE) { uint64_t v = c == 0 ? 60 : 30; _st.fps = v; rh_push_action(RH_ACT_SET_FPS, v); }
            else if (p == RH_PAGE_CODEC) { if ((c == 1) != ((_st.flags & RH_FLAG_HEVC) != 0)) { _st.flags ^= RH_FLAG_HEVC; rh_push_action(RH_ACT_TOGGLE_HEVC, 0); } }
            else if (p == RH_PAGE_QUALITY && c < 3) { _st.flags = (_st.flags & ~RH_FLAG_QUALITY_MASK) | ((uint64_t)c << RH_FLAG_QUALITY_SHIFT); rh_push_action(RH_ACT_SET_QUALITY, (uint64_t)c); }
            else if (p == RH_PAGE_CAM_FRAME && c < 3) { _st.flags = (_st.flags & ~RH_FLAG_CAM_FRAME_MASK) | ((uint64_t)c << RH_FLAG_CAM_FRAME_SHIFT); rh_push_action(RH_ACT_SET_CAM_FRAME, (uint64_t)c); }
        }
        _st.optionsPage = RH_PAGE_ROOT;
    }
    if (self.onLayoutChanged) self.onLayoutChanged();
    self.needsDisplay = YES;
}

- (void)mouseDown:(NSEvent *)event {
    CGPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    int tag = rh_hits_test(&_hits, pt);
    self.dragKind = RH_DRAG_NONE; self.dragMoved = NO;
    self.dragStartPt = pt; self.dragStartScreenPt = NSEvent.mouseLocation;
    self.dragStartWinFrame = self.window.frame; _st.pressedTag = tag;

    if (tag >= RH_HIT_MENU_ITEM_BASE) { [self handleMenuClick:(tag - RH_HIT_MENU_ITEM_BASE)]; return; }
    if (_st.openMenu != RH_MENU_NONE && tag != RH_HIT_MENU_SHELL && tag != RH_HIT_ARROW_MIC &&
        tag != RH_HIT_ARROW_CAM && tag != RH_HIT_TILE_OPTIONS) {
        _st.openMenu = RH_MENU_NONE; _st.optionsPage = RH_PAGE_ROOT;
        if (self.onLayoutChanged) self.onLayoutChanged();
        self.needsDisplay = YES; return;
    }
    if (_st.kind == RH_KIND_LIVE) {
        self.dragKind = RH_DRAG_WINDOW;
        if (tag == RH_HIT_LIVE_GRIP) [[NSCursor closedHandCursor] set];
        self.needsDisplay = YES; return;
    }
    if (tag == RH_HIT_ARROW_MIC) { [self toggleMenu:RH_MENU_MIC anchorY:RH_TILE_Y]; return; }
    if (tag == RH_HIT_ARROW_CAM && !(_st.flags & RH_FLAG_CAM_UNAVAILABLE)) { [self toggleMenu:RH_MENU_CAM anchorY:RH_TILE_Y]; return; }
    if (tag == RH_HIT_TILE_OPTIONS) { [self toggleMenu:RH_MENU_OPTIONS anchorY:RH_TILE_Y + RH_TILE_H]; return; }
    if (tag >= RH_HIT_MODE_0 && tag <= RH_HIT_MODE_2) { _st.mode = (uint64_t)(tag - RH_HIT_MODE_0); rh_push_action(RH_ACT_SET_MODE, _st.mode); self.needsDisplay = YES; return; }
    if (tag == RH_HIT_TILE_MIC) { _st.flags ^= RH_FLAG_MIC_ON; rh_push_action(RH_ACT_TOGGLE_MIC, 0); self.needsDisplay = YES; return; }
    if (tag == RH_HIT_TILE_SYS) { _st.flags ^= RH_FLAG_SYS_ON; rh_push_action(RH_ACT_TOGGLE_SYS, 0); self.needsDisplay = YES; return; }
    if (tag == RH_HIT_TILE_CAM && !(_st.flags & RH_FLAG_CAM_UNAVAILABLE)) { _st.flags ^= RH_FLAG_CAM_ON; rh_push_action(RH_ACT_TOGGLE_CAM, 0); self.needsDisplay = YES; return; }
    if (tag == RH_HIT_TILE_CLICKS) { _st.flags ^= RH_FLAG_CLICKS_ON; rh_push_action(RH_ACT_TOGGLE_CLICKS, 0); self.needsDisplay = YES; return; }
    if (tag == RH_HIT_TILE_KEYS) { _st.flags ^= RH_FLAG_KEYS_ON; rh_push_action(RH_ACT_TOGGLE_KEYS, 0); self.needsDisplay = YES; return; }
    if (tag == RH_HIT_RECORD) { rh_push_action(RH_ACT_START_RECORD, 0); return; }

    if ((_st.kind == RH_KIND_PROMPT || (_st.kind == RH_KIND_SELECTION && _st.mode == RH_MODE_AREA)) && tag == RH_HIT_NONE) {
        self.dragStartSel = _st.selRect;
        if (_st.kind == RH_KIND_SELECTION && !_st.cropMode) {
            static const int kH[8][2] = { {-1,-1},{0,-1},{1,-1},{1,0},{1,1},{0,1},{-1,1},{-1,0} };
            for (int i = 0; i < 8; i++) {
                if (CGRectContainsPoint(rh_handle_hit_rect(_st.selRect, kH[i][0], kH[i][1]), pt)) {
                    self.dragKind = RH_DRAG_SEL_RESIZE; self.resizeDx = kH[i][0]; self.resizeDy = kH[i][1]; return;
                }
            }
            if (CGRectContainsPoint(_st.selRect, pt)) { self.dragKind = RH_DRAG_SEL_MOVE; return; }
        }
        self.dragKind = RH_DRAG_SEL_NEW;
        _st.selRect = CGRectMake(round(pt.x), round(pt.y), 0.0, 0.0);
        self.needsDisplay = YES;
    }
}

- (void)mouseDragged:(NSEvent *)event {
    if (self.dragKind == RH_DRAG_WINDOW) {
        NSPoint cur = NSEvent.mouseLocation;
        CGFloat dx = cur.x - self.dragStartScreenPt.x, dy = cur.y - self.dragStartScreenPt.y;
        if (!self.dragMoved && hypot(dx, dy) < 3.0) return;
        self.dragMoved = YES;
        NSRect sf = (self.window.screen ?: NSScreen.mainScreen).frame;
        CGFloat minX = NSMinX(sf) + RH_LIVE_EDGE - RH_SHADOW_PAD_X, maxX = NSMaxX(sf) - RH_LIVE_EDGE - RH_LIVE_W - RH_SHADOW_PAD_X;
        CGFloat minY = NSMinY(sf) + RH_LIVE_EDGE - RH_SHADOW_PAD_BOT, maxY = NSMaxY(sf) - RH_LIVE_EDGE - RH_LIVE_CELL - RH_SHADOW_PAD_BOT;
        NSPoint org = NSMakePoint(round(fmin(fmax(self.dragStartWinFrame.origin.x + dx, minX), fmax(maxX, minX))),
                                  round(fmin(fmax(self.dragStartWinFrame.origin.y + dy, minY), fmax(maxY, minY))));
        [self.window setFrameOrigin:org];
        if (self.onLiveDragged) self.onLiveDragged(org);
        return;
    }
    CGPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    CGFloat bw = self.bounds.size.width, bh = self.bounds.size.height;
    CGFloat px = round(fmin(fmax(pt.x, 0.0), bw)), py = round(fmin(fmax(pt.y, 0.0), bh));
    CGFloat sx = round(fmin(fmax(self.dragStartPt.x, 0.0), bw)), sy = round(fmin(fmax(self.dragStartPt.y, 0.0), bh));
    CGRect s0 = self.dragStartSel;
    if (self.dragKind == RH_DRAG_SEL_NEW) {
        _st.selRect = CGRectMake(fmin(sx, px), fmin(sy, py), fabs(px - sx), fabs(py - sy));
        self.dragMoved = YES; self.needsDisplay = YES;
    } else if (self.dragKind == RH_DRAG_SEL_MOVE) {
        _st.selRect = CGRectMake(round(fmin(fmax(s0.origin.x + (px - sx), 0.0), fmax(bw - s0.size.width, 0.0))),
                                 round(fmin(fmax(s0.origin.y + (py - sy), 0.0), fmax(bh - s0.size.height, 0.0))),
                                 s0.size.width, s0.size.height);
        self.dragMoved = YES; self.needsDisplay = YES;
    } else if (self.dragKind == RH_DRAG_SEL_RESIZE) {
        CGFloat x0 = s0.origin.x, y0 = s0.origin.y, x1 = CGRectGetMaxX(s0), y1 = CGRectGetMaxY(s0);
        if (self.resizeDx < 0) x0 = fmin(fmax(s0.origin.x + (px - sx), 0.0), x1 - RH_MIN_SEL_SIDE);
        else if (self.resizeDx > 0) x1 = fmax(fmin(x1 + (px - sx), bw), x0 + RH_MIN_SEL_SIDE);
        if (self.resizeDy < 0) y0 = fmin(fmax(s0.origin.y + (py - sy), 0.0), y1 - RH_MIN_SEL_SIDE);
        else if (self.resizeDy > 0) y1 = fmax(fmin(y1 + (py - sy), bh), y0 + RH_MIN_SEL_SIDE);
        _st.selRect = CGRectMake(round(x0), round(y0), round(x1 - x0), round(y1 - y0));
        self.dragMoved = YES; self.needsDisplay = YES;
    }
}

- (void)mouseUp:(NSEvent *)event {
    CGPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    int tag = rh_hits_test(&_hits, pt);
    RhDragKind dk = self.dragKind; BOOL moved = self.dragMoved;
    self.dragKind = RH_DRAG_NONE; self.dragMoved = NO; _st.pressedTag = RH_HIT_NONE;

    if (dk == RH_DRAG_WINDOW && !moved) {
        if (tag == RH_HIT_LIVE_STOP) rh_push_action(RH_ACT_STOP, 0);
        else if (tag == RH_HIT_LIVE_PAUSE) rh_push_action(RH_ACT_TOGGLE_PAUSE, 0);
        else if (tag == RH_HIT_LIVE_MIC && !(_st.flags & RH_FLAG_MIC_UNAVAIL)) { _st.flags ^= RH_FLAG_MIC_ON; rh_push_action(RH_ACT_TOGGLE_MIC, 0); }
        else if (tag == RH_HIT_LIVE_SYS && !(_st.flags & RH_FLAG_SYS_UNAVAIL)) { _st.flags ^= RH_FLAG_SYS_ON; rh_push_action(RH_ACT_TOGGLE_SYS, 0); }
        else if (tag == RH_HIT_LIVE_CAM && !(_st.flags & RH_FLAG_CAM_UNAVAILABLE)) { _st.flags ^= RH_FLAG_CAM_ON; rh_push_action(RH_ACT_TOGGLE_CAM, 0); }
        else if (tag == RH_HIT_LIVE_ANNOT) { _st.flags ^= RH_FLAG_ANNOT_ON; rh_push_action(RH_ACT_TOGGLE_ANNOT, 0); }
        else if (tag == RH_HIT_LIVE_ASK_DISCARD) { _st.discardConfirmLocal = YES; if (self.onDiscardConfirmChanged) self.onDiscardConfirmChanged(YES); }
        else if (tag == RH_HIT_LIVE_DISCARD) { _st.discardConfirmLocal = NO; if (self.onDiscardConfirmChanged) self.onDiscardConfirmChanged(NO); rh_push_action(RH_ACT_DISCARD, 0); }
        else if (tag == RH_HIT_LIVE_KEEP) { _st.discardConfirmLocal = NO; if (self.onDiscardConfirmChanged) self.onDiscardConfirmChanged(NO); }
    } else if (dk == RH_DRAG_SEL_NEW || dk == RH_DRAG_SEL_MOVE || dk == RH_DRAG_SEL_RESIZE) {
        if (moved && _st.selRect.size.width >= RH_MIN_SEL_SIDE && _st.selRect.size.height >= RH_MIN_SEL_SIDE) {
            _st.hasSelRect = YES; _st.cropMode = NO;
            CGRect cg = self.window ? rh_place_local_to_cg(_st.selRect, self.window.frame, rh_primary_height()) : _st.selRect;
            rh_store_rect(cg.origin.x, cg.origin.y, cg.size.width, cg.size.height);
            if (_st.kind == RH_KIND_PROMPT) _st.kind = RH_KIND_SELECTION;
        } else if (self.dragStartSel.size.width >= RH_MIN_SEL_SIDE) {
            _st.selRect = self.dragStartSel;
        }
    }
    [self updateHoverAt:pt];
    if (_st.discardConfirmLocal && tag != RH_HIT_LIVE_ASK_DISCARD && self.onDiscardConfirmChanged) self.onDiscardConfirmChanged(YES);
    self.needsDisplay = YES;
}

@end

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
    p.sharingType = NSWindowSharingNone;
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
    rh_store_rect(x, y, w, h);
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