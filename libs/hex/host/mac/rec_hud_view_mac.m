// Floating panel and interactive view for the macOS Screen Recording HUD (#4247, #4268, #4281).

#import "rec_hud_view.h"
#import <AVFoundation/AVFoundation.h>
#include <math.h>
#include <string.h>

// ---- Non-prompting camera discovery ----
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

// ---- Non-activating floating panel ----
@implementation HexRecHudPanel
- (BOOL)canBecomeKeyWindow { return self.allowKey; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

// ---- Interactive HUD view (isFlipped = YES) ----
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
        self.panes = hex_rh_panes_make(self.bounds, _st.dark, ^(CGContextRef ctx, int which) {
            [ws paint:ctx pane:which];
        });
        [self addSubview:(NSView *)self.panes];
    }
    const NSInteger kinds[RH_PANE_COUNT] = { (NSInteger)_st.kind, RH_KIND_SETUP, _st.openMenu * 10 + _st.optionsPage };
    for (int i = 0; i < RH_PANE_COUNT; i++) hex_rh_panes_place(self.panes, i, _at[i], [self radius:i], kinds[i]);
    hex_rh_panes_redraw(self.panes);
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
    if (_st.kind == RH_KIND_PROCESSING) { hex_rh_panes_redraw_in(self.panes, RH_PANE_PILL, _at[RH_PANE_PILL]); return; }
    BOOL mic = hg_meter_step(&_st.mic, dt), sys = hg_meter_step(&_st.sys, dt);
    if (!mic && !sys) return;
    if (_st.kind == RH_KIND_SELECTION) self.needsDisplay = YES;
    else if (_st.kind == RH_KIND_LIVE && !rh_live_confirming(&_st)) hex_rh_panes_redraw_in(self.panes, RH_PANE_PILL, rh_live_meter_rect(_at[RH_PANE_PILL]));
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
        hex_rh_push_action(RH_ACT_CANCEL, 0);
    } else if ((event.keyCode == 36 || event.keyCode == 76) && _st.openMenu == RH_MENU_NONE) {
        if (_st.kind == RH_KIND_SETUP || _st.kind == RH_KIND_SELECTION) hex_rh_push_action(RH_ACT_START_RECORD, 0);
    } else if (event.keyCode == 49 && _st.kind == RH_KIND_PROMPT) {
        _st.mode = RH_MODE_SCREEN; hex_rh_push_action(RH_ACT_SET_MODE, RH_MODE_SCREEN);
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
            if (_st.flags & bit) { _st.flags &= ~bit; hex_rh_push_action(tog, 0); }
        } else if (!isCam || !(_st.flags & RH_FLAG_CAM_UNAVAILABLE)) {
            if (isCam) self.camSelIdx = (idx == 1) ? -1 : (idx - 2);
            else self.micSelIdx = (idx == 1) ? -1 : (idx - 2);
            hex_rh_push_action(sel, (uint64_t)(idx - 1));
            if (!(_st.flags & bit)) { _st.flags |= bit; hex_rh_push_action(tog, 0); }
        }
        _st.openMenu = RH_MENU_NONE;
    } else if (_st.openMenu == RH_MENU_OPTIONS && _st.optionsPage == RH_PAGE_ROOT) {
        if (idx == 0) { _st.flags ^= RH_FLAG_RECORD_2X; hex_rh_push_action(RH_ACT_TOGGLE_2X, 0); }
        else if (idx >= 1 && idx <= 5) _st.optionsPage = RH_PAGE_SIZE + (idx - 1);
        else if (idx == 6) { _st.flags ^= RH_FLAG_CLICKS_ON; hex_rh_push_action(RH_ACT_TOGGLE_CLICKS, 0); }
        else if (idx == 7) { _st.flags ^= RH_FLAG_KEYS_ON; hex_rh_push_action(RH_ACT_TOGGLE_KEYS, 0); }
        else if (idx == 8) {
            _st.fps = 60; _st.maxHeight = 0;
            _st.flags = (_st.flags & ~(RH_FLAG_HEVC | RH_FLAG_CLICKS_ON | RH_FLAG_KEYS_ON | RH_FLAG_QUALITY_MASK | RH_FLAG_CAM_FRAME_MASK))
                        | RH_FLAG_RECORD_2X | (1ull << RH_FLAG_QUALITY_SHIFT) | RH_FLAG_SHOW_KEYS_TILE;
            hex_rh_push_action(RH_ACT_RESTORE_DEFAULTS, 0);
        } else if (idx == 9) _st.openMenu = RH_MENU_NONE;
    } else if (_st.openMenu == RH_MENU_OPTIONS) {
        int p = _st.optionsPage, c = idx - 1;
        if (c >= 0) {
            if (p == RH_PAGE_SIZE && c < 4) { static const uint64_t kH[4] = {0,1440,1080,720}; _st.maxHeight = kH[c]; hex_rh_push_action(RH_ACT_SET_MAX_H, kH[c]); }
            else if (p == RH_PAGE_RATE) { uint64_t v = c == 0 ? 60 : 30; _st.fps = v; hex_rh_push_action(RH_ACT_SET_FPS, v); }
            else if (p == RH_PAGE_CODEC) { if ((c == 1) != ((_st.flags & RH_FLAG_HEVC) != 0)) { _st.flags ^= RH_FLAG_HEVC; hex_rh_push_action(RH_ACT_TOGGLE_HEVC, 0); } }
            else if (p == RH_PAGE_QUALITY && c < 3) { _st.flags = (_st.flags & ~RH_FLAG_QUALITY_MASK) | ((uint64_t)c << RH_FLAG_QUALITY_SHIFT); hex_rh_push_action(RH_ACT_SET_QUALITY, (uint64_t)c); }
            else if (p == RH_PAGE_CAM_FRAME && c < 3) { _st.flags = (_st.flags & ~RH_FLAG_CAM_FRAME_MASK) | ((uint64_t)c << RH_FLAG_CAM_FRAME_SHIFT); hex_rh_push_action(RH_ACT_SET_CAM_FRAME, (uint64_t)c); }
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
    if (tag >= RH_HIT_MODE_0 && tag <= RH_HIT_MODE_2) { _st.mode = (uint64_t)(tag - RH_HIT_MODE_0); hex_rh_push_action(RH_ACT_SET_MODE, _st.mode); self.needsDisplay = YES; return; }
    if (tag == RH_HIT_TILE_MIC) { _st.flags ^= RH_FLAG_MIC_ON; hex_rh_push_action(RH_ACT_TOGGLE_MIC, 0); self.needsDisplay = YES; return; }
    if (tag == RH_HIT_TILE_SYS) { _st.flags ^= RH_FLAG_SYS_ON; hex_rh_push_action(RH_ACT_TOGGLE_SYS, 0); self.needsDisplay = YES; return; }
    if (tag == RH_HIT_TILE_CAM && !(_st.flags & RH_FLAG_CAM_UNAVAILABLE)) { _st.flags ^= RH_FLAG_CAM_ON; hex_rh_push_action(RH_ACT_TOGGLE_CAM, 0); self.needsDisplay = YES; return; }
    if (tag == RH_HIT_TILE_CLICKS) { _st.flags ^= RH_FLAG_CLICKS_ON; hex_rh_push_action(RH_ACT_TOGGLE_CLICKS, 0); self.needsDisplay = YES; return; }
    if (tag == RH_HIT_TILE_KEYS) { _st.flags ^= RH_FLAG_KEYS_ON; hex_rh_push_action(RH_ACT_TOGGLE_KEYS, 0); self.needsDisplay = YES; return; }
    if (tag == RH_HIT_RECORD) { hex_rh_push_action(RH_ACT_START_RECORD, 0); return; }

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
        if (tag == RH_HIT_LIVE_STOP) hex_rh_push_action(RH_ACT_STOP, 0);
        else if (tag == RH_HIT_LIVE_PAUSE) hex_rh_push_action(RH_ACT_TOGGLE_PAUSE, 0);
        else if (tag == RH_HIT_LIVE_MIC && !(_st.flags & RH_FLAG_MIC_UNAVAIL)) { _st.flags ^= RH_FLAG_MIC_ON; hex_rh_push_action(RH_ACT_TOGGLE_MIC, 0); }
        else if (tag == RH_HIT_LIVE_SYS && !(_st.flags & RH_FLAG_SYS_UNAVAIL)) { _st.flags ^= RH_FLAG_SYS_ON; hex_rh_push_action(RH_ACT_TOGGLE_SYS, 0); }
        else if (tag == RH_HIT_LIVE_CAM && !(_st.flags & RH_FLAG_CAM_UNAVAILABLE)) { _st.flags ^= RH_FLAG_CAM_ON; hex_rh_push_action(RH_ACT_TOGGLE_CAM, 0); }
        else if (tag == RH_HIT_LIVE_ANNOT) { _st.flags ^= RH_FLAG_ANNOT_ON; hex_rh_push_action(RH_ACT_TOGGLE_ANNOT, 0); }
        else if (tag == RH_HIT_LIVE_ASK_DISCARD) { _st.discardConfirmLocal = YES; if (self.onDiscardConfirmChanged) self.onDiscardConfirmChanged(YES); }
        else if (tag == RH_HIT_LIVE_DISCARD) { _st.discardConfirmLocal = NO; if (self.onDiscardConfirmChanged) self.onDiscardConfirmChanged(NO); hex_rh_push_action(RH_ACT_DISCARD, 0); }
        else if (tag == RH_HIT_LIVE_KEEP) { _st.discardConfirmLocal = NO; if (self.onDiscardConfirmChanged) self.onDiscardConfirmChanged(NO); }
    } else if (dk == RH_DRAG_SEL_NEW || dk == RH_DRAG_SEL_MOVE || dk == RH_DRAG_SEL_RESIZE) {
        if (moved && _st.selRect.size.width >= RH_MIN_SEL_SIDE && _st.selRect.size.height >= RH_MIN_SEL_SIDE) {
            _st.hasSelRect = YES; _st.cropMode = NO;
            CGRect cg = self.window ? rh_place_local_to_cg(_st.selRect, self.window.frame, rh_primary_height()) : _st.selRect;
            hex_rh_store_rect(cg.origin.x, cg.origin.y, cg.size.width, cg.size.height);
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
