// Blood Hex Meetings floating capsule panel (non-activating, never steals focus).
// C-ABI surface: hex_mac_meeting_capsule_update / poll / close.

#import "hex_host.h"
#import "meeting_capsule_wave.h"
#import "meeting_capsule_anim.h"
#import <AppKit/AppKit.h>
#import <QuartzCore/CADisplayLink.h>
#import <QuartzCore/QuartzCore.h>
#import <dispatch/dispatch.h>
#include <math.h>
#include <pthread.h>

uint64_t hex_mac_meeting_capsule_update(uint64_t kind, uint64_t corner, uint64_t flags, uint64_t elapsed_sec, uint64_t countdown_sec, float level, const uint8_t *title, uint64_t title_len, const uint8_t *subtitle, uint64_t subtitle_len, const uint8_t *url, uint64_t url_len);
uint64_t hex_mac_meeting_capsule_poll(void);
uint64_t hex_mac_meeting_capsule_close(void);

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_meeting_capsule(uint64_t kind, BOOL expanded, BOOL dark, uint64_t flags,
                                 uint64_t elapsed_sec, uint64_t countdown_sec,
                                 float level, double phase,
                                 NSString *title, NSString *subtitle, NSString *url);
#endif

#import "meeting_capsule_views.h"

#define CAPSULE_RING_CAP 32u
static pthread_mutex_t g_capsule_ring_lock = PTHREAD_MUTEX_INITIALIZER;
static uint32_t g_capsule_ring[CAPSULE_RING_CAP], g_capsule_ring_w = 0, g_capsule_ring_r = 0;

static void capsule_push_action(uint32_t tag) {
    pthread_mutex_lock(&g_capsule_ring_lock);
    if ((uint32_t)(g_capsule_ring_w - g_capsule_ring_r) < CAPSULE_RING_CAP) {
        g_capsule_ring[g_capsule_ring_w % CAPSULE_RING_CAP] = tag;
        g_capsule_ring_w++;
    }
    pthread_mutex_unlock(&g_capsule_ring_lock);
#ifndef HEX_PARITY_SNAPSHOT
    hex_mac_wake_ui();
#endif
}

@interface HexMeetingCapsule : NSObject <HexCapsuleSurfaceDelegate> {
    CapStage _stage;
    CapThrow _throw;
}
@property (nonatomic, strong) HexCapsulePanel *panel;
@property (nonatomic, strong) HexCapsuleSurfaceView *surface;
@property (nonatomic, strong, nullable) id displayLink;
@property (nonatomic, strong, nullable) HexCapLinkProxy *linkProxy;
@property (nonatomic, assign) int linkTier;
@property (nonatomic, assign) double stayLeft, hoverExitDeadline;
@property (nonatomic, assign) CFTimeInterval lastTickTime, elapsedBaseTime, countdownBaseTime, stayResumeTime;
@property (nonatomic, assign) uint64_t kind, corner, flags, elapsedBaseSec, countdownBaseSec;
@property (nonatomic, assign) BOOL expanded, pinnedExpanded, exiting, stageMoving, elapsedValid, countdownValid, stayRunning, appearanceSet, appearanceDark;
@property (nonatomic, assign) float level;
@property (nonatomic, assign) NSSize contentSize, boxSize;
@property (nonatomic, weak, nullable) NSScreen *glideScreen;
@property (nonatomic, copy) NSString *titleText, *subtitleText, *urlText;
@end

@implementation HexMeetingCapsule
- (instancetype)init {
    if (!(self = [super init])) return nil;
    _titleText = @""; _subtitleText = @""; _urlText = @"";
    _contentSize = NSMakeSize(150.0, kCapHeaderH); _boxSize = _contentSize;
    NSSize ws = NSMakeSize(_boxSize.width + kCapPadL + kCapPadR, _boxSize.height + kCapPadT + kCapPadB);
    HexCapsulePanel *panel = [[HexCapsulePanel alloc] initWithContentRect:NSMakeRect(16, 800, ws.width, ws.height)
        styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel) backing:NSBackingStoreBuffered defer:NO];
    panel.becomesKeyOnlyIfNeeded = YES; panel.level = NSFloatingWindowLevel;
    panel.sharingType = NSWindowSharingNone;
    panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorStationary
        | NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    panel.opaque = NO; panel.backgroundColor = NSColor.clearColor; panel.hasShadow = NO;
    panel.hidesOnDeactivate = NO; panel.releasedWhenClosed = NO; panel.movableByWindowBackground = NO;
    panel.acceptsMouseMovedEvents = YES;
    HexCapsuleSurfaceView *surface = [[HexCapsuleSurfaceView alloc] initWithFrame:NSMakeRect(0, 0, ws.width, ws.height)];
    surface.delegate = self; surface.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    panel.contentView = surface;
    _panel = panel; _surface = surface;
    if (@available(macOS 14.0, *)) {
        HexCapLinkProxy *proxy = [[HexCapLinkProxy alloc] init];
        proxy.target = self; proxy.action = @selector(onDisplayLink:);
        CADisplayLink *dl = [panel displayLinkWithTarget:proxy selector:@selector(tick:)];
        dl.paused = YES;
        [dl addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
        _linkProxy = proxy; _displayLink = dl;
    }
    cap_stage_reset(&_stage); cap_throw_reset(&_throw);
    return self;
}
- (void)dealloc {
    if (@available(macOS 14.0, *)) { [(CADisplayLink *)_displayLink invalidate]; }
    _displayLink = nil;
}
- (uint64_t)currentElapsedAt:(CFTimeInterval)now {
    if (_kind == 5) return _elapsedBaseSec;
    double dt = (_elapsedValid && !(_flags & kCapFlagPaused)) ? fmax(0.0, now - _elapsedBaseTime) : 0.0;
    uint64_t extra = (uint64_t)floor(dt);
    return (extra > UINT64_MAX - _elapsedBaseSec) ? UINT64_MAX : _elapsedBaseSec + extra;
}
- (double)currentCountdownRemAt:(CFTimeInterval)now {
    if (!_countdownValid || _countdownBaseSec == 0) return 0.0;
    return fmax(0.0, (double)_countdownBaseSec - fmax(0.0, now - _countdownBaseTime));
}
- (double)currentStayPastAt:(CFTimeInterval)now {
    double left = _stayLeft - (_stayRunning ? fmax(0.0, now - _stayResumeTime) : 0.0);
    return 1.0 - fmax(0.0, fmin(kCapReadyStay, left)) / kCapReadyStay;
}
- (NSPoint)currentPillScreenOrigin {
    NSRect wf = _panel.frame, pr = cap_pill_in_bounds(wf.size, _surface.animSize, _corner, NO);
    return NSMakePoint(wf.origin.x + pr.origin.x, wf.origin.y + wf.size.height - NSMaxY(pr));
}
- (BOOL)waveActive {
    if (_kind != 1 || _exiting) return NO;
    float rms = (_flags & kCapFlagPaused) ? 0.0f : _level;
    return rms >= HEX_WAVE_FLOOR || [_surface waveScope]->presence > 0.001f;
}
- (void)syncDisplayLink {
    if (@available(macOS 14.0, *)) {
        CADisplayLink *dl = (CADisplayLink *)_displayLink;
        if (!dl) return;
        int tier = 0;
        if (_stageMoving || _throw.gliding || _exiting || _hoverExitDeadline > 0.0) tier = 3;
        else if ([self waveActive]) tier = 2;
        else if ((_kind == 3 && _countdownBaseSec > 0) || (_kind == 5 && _stayRunning)) tier = 1;
        if (tier == 0) { dl.paused = YES; _linkTier = 0; _lastTickTime = 0.0; return; }
        if (tier != _linkTier) {
            if (tier == 3) dl.preferredFrameRateRange = CAFrameRateRangeMake(80.0f, 120.0f, 120.0f);
            else if (tier == 2) dl.preferredFrameRateRange = CAFrameRateRangeMake(60.0f, 120.0f, 120.0f);
            else dl.preferredFrameRateRange = CAFrameRateRangeMake(30.0f, 60.0f, 60.0f);
            _linkTier = tier;
        }
        if (dl.paused) { _lastTickTime = 0.0; dl.paused = NO; }
    }
}
- (void)applyStageToSurface {
    _surface.targetSize = _contentSize;
    _surface.animSize = NSMakeSize((CGFloat)cap_grid(_stage.w.x), (CGFloat)cap_grid(_stage.h.x));
    _surface.animRadius = (CGFloat)_stage.radius.x;
    _surface.animFieldW = (CGFloat)cap_grid(_stage.field_w.x);
    _surface.animScale = (CGFloat)cap_stage_scale(&_stage);
    _surface.animPresence = (CGFloat)cap_anim_clamp(_stage.presence.x, 0.0f, 1.0f);
    _surface.veilX = (CGFloat)_stage.veil_x;
    _surface.veilY = (CGFloat)_stage.veil_y;
    _surface.stageMoving = _stageMoving;
    if (_kind == 1) {
        int n = cap_recording_row_count(_flags);
        CGFloat step = kCapRowH + kCapRowGap;
        for (int ord = 0; ord < n; ord++) {
            float a = cap_stage_row_alpha(&_stage, ord, (float)kCapPanelW, (float)(kCapHeaderH + (CGFloat)ord * step), (float)kCapRowH);
            [_surface setRowAlpha:a atIndex:ord];
        }
    } else if (_kind == 2) {
        bool rules = false;
        _surface.offerAlpha = (CGFloat)cap_stage_offer_page(&_stage, &rules);
        _surface.offerShowRules = rules;
        _surface.offerPageW = cap_compute_size(2, rules, _flags, _elapsedBaseSec, _titleText, _subtitleText).width;
    }
    CGFloat wantA = _surface.animPresence;
    if (fabs(_panel.alphaValue - wantA) > 0.0005 || (wantA <= 0.0) != (_panel.alphaValue <= 0.0) || (wantA >= 1.0) != (_panel.alphaValue >= 1.0))
        _panel.alphaValue = wantA;
}
- (void)syncPanelFrameAllowShrink:(BOOL)allowShrink forceScreen:(nullable NSScreen *)forcedScreen {
    if (_surface.dragging || _throw.gliding) return;
    NSScreen *screen = forcedScreen ?: (_panel.isVisible ? cap_screen_at(NSMakePoint(NSMidX(_panel.frame), NSMidY(_panel.frame))) : ([NSScreen mainScreen] ?: [NSScreen screens].firstObject));
    if (!screen) return;
    NSRect vf = screen.visibleFrame;
    CGFloat maxW = fmax(160.0, vf.size.width - 24.0);
    CGFloat cw = fmin(_contentSize.width, maxW), ch = _contentSize.height;
    CGFloat aw = fmin((CGFloat)ceilf(_stage.w.x), maxW), ah = (CGFloat)ceilf(_stage.h.x);
    CGFloat needW = allowShrink ? cw : fmax(_boxSize.width, fmax(cw, aw));
    CGFloat needH = allowShrink ? ch : fmax(_boxSize.height, fmax(ch, ah));
    if (!_panel.isVisible) { needW = cw; needH = ch; }
    if (needW > maxW) needW = maxW;
    NSSize nextBox = NSMakeSize(needW, needH);
    NSSize winSize = NSMakeSize(nextBox.width + kCapPadL + kCapPadR, nextBox.height + kCapPadT + kCapPadB);
    NSPoint pillCorner = cap_corner_origin(_corner & 3u, _surface.animSize.width > 1.0 ? _surface.animSize : NSMakeSize(cw, ch), vf);
    NSPoint winOrigin = cap_win_origin_for_pill(pillCorner, winSize, _surface.animSize.width > 1.0 ? _surface.animSize : NSMakeSize(cw, ch), _corner & 3u);
    NSRect target = NSMakeRect(round(winOrigin.x), round(winOrigin.y), winSize.width, winSize.height);
    _boxSize = nextBox;
    NSRect cur = _panel.frame;
    if (_panel.isVisible && fabs(cur.origin.x - target.origin.x) <= 0.1 && fabs(cur.origin.y - target.origin.y) <= 0.1 &&
        fabs(cur.size.width - target.size.width) <= 0.1 && fabs(cur.size.height - target.size.height) <= 0.1) return;
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    [_panel setFrame:target display:_panel.isVisible];
    _surface.frame = NSMakeRect(0.0, 0.0, winSize.width, winSize.height);
    [CATransaction commit];
}
- (void)finishExit {
    _exiting = NO; _stageMoving = NO; _kind = 0; _expanded = NO; _pinnedExpanded = NO;
    _elapsedValid = NO; _countdownValid = NO; _stayRunning = NO; _flags = 0; _hoverExitDeadline = 0.0;
    cap_stage_reset(&_stage); cap_throw_reset(&_throw);
    [_panel orderOut:nil]; _panel.alphaValue = 1.0;
    [self syncDisplayLink];
}
- (void)onDisplayLink:(id)sender {
    if (_kind == 0) { [self syncDisplayLink]; return; }
    CFTimeInterval ts = CACurrentMediaTime();
    if (@available(macOS 14.0, *)) {
        CADisplayLink *dl = (CADisplayLink *)sender;
        if (dl && dl.targetTimestamp > 0.0) ts = dl.targetTimestamp;
    }
    double dt = (_lastTickTime > 0.0 && ts > _lastTickTime) ? fmin(0.1, fmax(1.0 / 240.0, ts - _lastTickTime)) : (1.0 / 120.0);
    _lastTickTime = ts;
    CFTimeInterval now = CACurrentMediaTime();
    if (_hoverExitDeadline > 0.0 && now >= _hoverExitDeadline) {
        _hoverExitDeadline = 0.0;
        if (!_surface.pointerInside && !_pinnedExpanded && _kind == 1 && _expanded) {
            _expanded = NO;
            [self pushSurfaceStateAt:now];
        }
    }

    BOOL reduced = cap_reduce_motion();
    BOOL wasMoving = _stageMoving;
    float tw = _exiting ? _stage.w.to : (float)_contentSize.width;
    float th = _exiting ? _stage.h.to : (float)_contentSize.height;
    float tfw = _exiting ? _stage.field_w.to : (float)cap_field_width_for(_kind, _contentSize.width, [self currentElapsedAt:now]);
    int vrows = _exiting ? _stage.prev_rows : ((_kind == 1 && _expanded) ? cap_recording_row_count(_flags) : 0);
    bool offerRules = _exiting ? (_stage.offer_t.to > 0.5f) : (_kind == 2 && _expanded);
    _stageMoving = cap_stage_step(&_stage, (float)dt, tw, th, (float)kCapRadius, tfw, _exiting ? 0.0f : 1.0f, vrows, offerRules, reduced);
    [self applyStageToSurface];

    if (_exiting && !_stageMoving && _stage.presence.x <= 0.005f) { [self finishExit]; return; }

    BOOL needFull = _stageMoving || wasMoving;
    BOOL waveChanged = NO;
    if (_kind == 1) {
        uint64_t el = [self currentElapsedAt:now];
        if (el != _surface.elapsedSec) {
            _surface.elapsedSec = el; needFull = YES;
            NSSize need = cap_compute_size(1, _expanded, _flags, el, _titleText, _subtitleText);
            if (fabs(need.width - _contentSize.width) > 0.1) { _contentSize = need; _stageMoving = YES; [self syncPanelFrameAllowShrink:NO forceScreen:nil]; }
        }
        float fw = _stage.field_w.x;
        waveChanged = hex_wave_step([_surface waveScope], (_flags & kCapFlagPaused) ? 0.0f : _level, (float)dt, fw, (_corner == 1 || _corner == 3));
    } else if (_kind == 3) {
        _surface.countdownRem = [self currentCountdownRemAt:now]; needFull = YES;
    } else if (_kind == 5) {
        _surface.stayPast = [self currentStayPastAt:now]; needFull = YES;
    }

    if (_throw.gliding) {
        if (_glideScreen) {
            NSPoint dst = cap_corner_origin(_throw.target_corner, _surface.animSize, _glideScreen.visibleFrame);
            _throw.tx = (float)dst.x; _throw.ty = (float)dst.y;
        }
        BOOL still = cap_throw_step_glide(&_throw, (float)dt);
        NSPoint wo = cap_win_origin_for_pill(NSMakePoint(_throw.x, _throw.y), _panel.frame.size, _surface.animSize, _corner);
        [_panel setFrameOrigin:NSMakePoint(round(wo.x), round(wo.y))];
        if (!still) {
            uint64_t nc = _throw.target_corner & 3u;
            BOOL changed = (nc != _corner);
            _corner = nc; _surface.corner = nc;
            [self syncPanelFrameAllowShrink:!_stageMoving forceScreen:nil];
            if (changed) { needFull = YES; capsule_push_action((uint32_t)(100u + nc)); }
        }
    } else if (!_stageMoving && wasMoving) {
        [self syncPanelFrameAllowShrink:YES forceScreen:nil];
    }

    if (needFull) _surface.needsDisplay = YES;
    else if (waveChanged && !NSIsEmptyRect(_surface.lastWaveRect)) [_surface setNeedsDisplayInRect:NSInsetRect(_surface.lastWaveRect, -1.0, -1.0)];
    [self syncDisplayLink];
}
- (void)pushSurfaceStateAt:(CFTimeInterval)now {
    uint64_t el = [self currentElapsedAt:now];
    _surface.kind = _kind; _surface.corner = _corner; _surface.flags = _flags; _surface.expanded = _expanded;
    _surface.elapsedSec = el; _surface.countdownSec = _countdownBaseSec;
    _surface.countdownRem = [self currentCountdownRemAt:now];
    _surface.stayPast = (_kind == 5) ? [self currentStayPastAt:now] : 0.0;
    _surface.titleText = _titleText; _surface.subtitleText = _subtitleText; _surface.urlText = _urlText;
    BOOL wantDark = (_kind == 1 || _kind == 5);
    if (!_appearanceSet || _appearanceDark != wantDark) {
        _panel.appearance = wantDark ? [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua] : nil;
        _appearanceSet = YES; _appearanceDark = wantDark;
    }
    _contentSize = cap_compute_size(_kind, _expanded, _flags, el, _titleText, _subtitleText);
}
- (void)applyKind:(uint64_t)kind corner:(uint64_t)corner flags:(uint64_t)flags elapsed:(uint64_t)elapsed
        countdown:(uint64_t)countdown level:(float)level title:(NSString *)title subtitle:(NSString *)subtitle url:(NSString *)url {
    uint64_t nc = corner & 3u;
    uint64_t nf = (kind == 1 || kind == 5) ? (flags & kCapFlagMask) : ((kind == 2) ? (flags & kCapFlagOfferMask) : 0u);
    NSString *nt = title ?: @"", *ns = subtitle ?: @"", *nu = url ?: @"";
    if (!_exiting && _kind == kind && kind == 1 && _panel.isVisible && _corner == nc && _flags == nf &&
        _elapsedValid && [nt isEqualToString:_titleText] && [ns isEqualToString:_subtitleText] && [nu isEqualToString:_urlText]) {
        _level = cap_clamp_level(level);
        if (elapsed != _elapsedBaseSec) {
            CGFloat oldTw = cap_timer_width(_elapsedBaseSec), newTw = cap_timer_width(elapsed);
            _elapsedBaseSec = elapsed; _elapsedBaseTime = CACurrentMediaTime(); _surface.elapsedSec = elapsed;
            if (oldTw != newTw) { _contentSize = cap_compute_size(1, _expanded, _flags, elapsed, _titleText, _subtitleText); _stageMoving = YES; [self syncPanelFrameAllowShrink:NO forceScreen:nil]; }
            _surface.needsDisplay = YES;
        }
        [self syncDisplayLink];
        return;
    }
    CFTimeInterval now = CACurrentMediaTime();
    BOOL wasHidden = (!_panel.isVisible || _kind == 0);
    BOOL kindChanged = (_kind != kind) || _exiting;
    _exiting = NO; _hoverExitDeadline = 0.0;
    if (kindChanged || (kind == 2 && ![nt isEqualToString:_titleText])) {
        if (!kindChanged && kind == 2 && _expanded) capsule_push_action(kCapTagOfferCancel);
        _expanded = NO; _pinnedExpanded = NO; [_surface cancelDrag]; cap_throw_reset(&_throw);
        if (kind == 1) hex_wave_reset([_surface waveScope], (float)kCapFieldRestW, (nc == 1 || nc == 3));
        if (kind == 5) { _stayLeft = kCapReadyStay; _stayResumeTime = now; _stayRunning = YES; }
    }
    _kind = kind; _corner = nc; _flags = nf; _level = cap_clamp_level(level);
    if (kindChanged || !_elapsedValid || elapsed != _elapsedBaseSec) { _elapsedBaseSec = elapsed; _elapsedBaseTime = now; _elapsedValid = YES; }
    if (kindChanged || !_countdownValid || countdown != _countdownBaseSec) { _countdownBaseSec = countdown; _countdownBaseTime = now; _countdownValid = YES; }
    _titleText = [nt copy]; _subtitleText = [ns copy]; _urlText = [nu copy];
    [self pushSurfaceStateAt:now];
    if (wasHidden || !_stage.initialized) {
        CGFloat fw = cap_field_width_for(_kind, _contentSize.width, [self currentElapsedAt:now]);
        cap_stage_begin_enter(&_stage, (float)_contentSize.width, (float)_contentSize.height, (float)kCapRadius, (float)fw,
                              (_kind == 1 && _expanded) ? cap_recording_row_count(_flags) : 0, (_kind == 2 && _expanded), cap_reduce_motion());
        _stageMoving = YES;
        [self applyStageToSurface];
        [self syncPanelFrameAllowShrink:YES forceScreen:nil];
        _panel.alphaValue = 0.0;
        _surface.needsDisplay = YES;
        [_panel orderFrontRegardless];
    } else {
        _stageMoving = YES;
        [self applyStageToSurface];
        [self syncPanelFrameAllowShrink:NO forceScreen:nil];
        _surface.needsDisplay = YES;
    }
    [self syncDisplayLink];
}
- (void)setRecordingExpanded:(BOOL)exp {
    if (_kind != 1 || _exiting || _expanded == exp) return;
    _expanded = exp; _hoverExitDeadline = 0.0;
    [self pushSurfaceStateAt:CACurrentMediaTime()];
    _stageMoving = YES;
    [self syncPanelFrameAllowShrink:NO forceScreen:nil];
    _surface.needsDisplay = YES;
    [self syncDisplayLink];
}
- (void)capsuleSurfaceHoverChanged:(BOOL)inside {
    if (_exiting) return;
    if (_kind == 1 && !_surface.dragging) {
        if (inside) { _hoverExitDeadline = 0.0; [self setRecordingExpanded:YES]; }
        else if (!_pinnedExpanded && _expanded) {
            if (_surface.pointerInTarget && fabsf(_stage.h.x - (float)_contentSize.height) > 2.0f) {
                _hoverExitDeadline = CACurrentMediaTime() + 0.08;
                [self syncDisplayLink];
            } else {
                [self setRecordingExpanded:NO];
            }
        }
    } else if (_kind == 5) {
        CFTimeInterval now = CACurrentMediaTime();
        if (inside && _stayRunning) { _stayLeft = fmax(0.0, _stayLeft - fmax(0.0, now - _stayResumeTime)); _stayRunning = NO; }
        else if (!inside && !_stayRunning) { _stayResumeTime = now; _stayRunning = YES; }
        _surface.stayPast = [self currentStayPastAt:now];
        _surface.needsDisplay = YES;
        [self syncDisplayLink];
    }
}
- (void)capsuleSurfaceClickedBackground {
    if (_exiting) return;
    if (_kind != 1) { [self syncPanelFrameAllowShrink:!_stageMoving forceScreen:nil]; return; }
    _pinnedExpanded = !_expanded; [self setRecordingExpanded:_pinnedExpanded];
}
- (void)capsuleSurfaceDragBeganAt:(CFTimeInterval)now {
    _hoverExitDeadline = 0.0;
    NSPoint po = [self currentPillScreenOrigin];
    cap_throw_press(&_throw, now, (float)po.x, (float)po.y);
}
- (void)capsuleSurfaceDraggedTo:(NSPoint)winOrigin at:(CFTimeInterval)now {
    [_panel setFrameOrigin:winOrigin];
    NSPoint po = [self currentPillScreenOrigin];
    cap_throw_sample(&_throw, now, (float)po.x, (float)po.y);
}
- (void)capsuleSurfaceDragEndedAt:(CFTimeInterval)now {
    (void)now;
    float vx = 0.0f, vy = 0.0f, cdx = 0.0f, cdy = 0.0f;
    cap_throw_velocity(&_throw, &vx, &vy);
    cap_throw_coast(vx, vy, &cdx, &cdy);
    NSPoint po = [self currentPillScreenOrigin];
    NSSize ps = _surface.animSize;
    NSPoint curMid = NSMakePoint(po.x + ps.width * 0.5, po.y + ps.height * 0.5);
    NSPoint predMid = NSMakePoint(curMid.x + cdx, curMid.y + cdy);
    NSScreen *curScreen = cap_screen_at(curMid);
    NSScreen *dstScreen = cap_screen_at(predMid);
    if (!dstScreen) return;
    uint64_t bestCorner = 0; CGFloat bestD = CGFLOAT_MAX;
    NSPoint bestOrigin = NSZeroPoint;
    for (uint64_t i = 0; i < 4; i++) {
        NSPoint o = cap_corner_origin(i, ps, dstScreen.visibleFrame);
        CGFloat dx = (o.x + ps.width * 0.5) - predMid.x, dy = (o.y + ps.height * 0.5) - predMid.y;
        CGFloat d = dx * dx + dy * dy;
        if (d < bestD) { bestD = d; bestCorner = i; bestOrigin = o; }
    }
    if (cap_reduce_motion() || dstScreen != curScreen) {
        BOOL changed = (bestCorner != _corner);
        _corner = bestCorner; _surface.corner = bestCorner;
        [self syncPanelFrameAllowShrink:!_stageMoving forceScreen:dstScreen];
        if (changed) { _surface.needsDisplay = YES; capsule_push_action((uint32_t)(100u + bestCorner)); }
    } else {
        _glideScreen = dstScreen;
        cap_throw_start_glide(&_throw, (float)po.x, (float)po.y, vx, vy, (float)bestOrigin.x, (float)bestOrigin.y, bestCorner);
        [self syncDisplayLink];
    }
}
- (void)setOfferMoreOpen:(BOOL)open {
    if (_kind != 2 || _exiting || _expanded == open) return;
    _expanded = open; [_surface cancelDrag];
    [self pushSurfaceStateAt:CACurrentMediaTime()];
    _stageMoving = YES;
    [self syncPanelFrameAllowShrink:NO forceScreen:nil];
    _surface.needsDisplay = YES;
    [self syncDisplayLink];
}
- (void)capsuleSurfaceAction:(uint32_t)tag {
    if (_exiting) return;
    if (_kind == 2 && tag == kCapTagOfferMore) { [self setOfferMoreOpen:YES]; capsule_push_action(tag); return; }
    if (_kind == 2 && tag == kCapTagOfferCancel) { [self setOfferMoreOpen:NO]; capsule_push_action(tag); return; }
    if (tag > 0) capsule_push_action(tag);
}
- (void)hideCapsule {
    [_surface cancelDrag]; _surface.pointerInside = NO; _surface.pointerInTarget = NO;
    _hoverExitDeadline = 0.0; cap_throw_reset(&_throw);
    if (_kind == 0) return;
    if (!_panel.isVisible) { [self finishExit]; return; }
    _exiting = YES; _stageMoving = YES;
    [self syncDisplayLink];
}
- (void)closeCapsule {
    [_surface cancelDrag];
    if (@available(macOS 14.0, *)) { [(CADisplayLink *)_displayLink invalidate]; }
    _displayLink = nil; _linkProxy = nil;
    [self finishExit];
}
@end

static HexMeetingCapsule *g_capsule = nil;
static pthread_mutex_t g_capsule_seq_lock = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_capsule_seq = 0, g_capsule_close_seq = 0, g_capsule_applied_close_seq = 0;

static void capsule_close_on_main(uint64_t close_seq) {
    if (g_capsule) { [g_capsule closeCapsule]; g_capsule = nil; }
    if (close_seq > g_capsule_applied_close_seq) g_capsule_applied_close_seq = close_seq;
}
static void capsule_apply_update(uint64_t seq, uint64_t kind, uint64_t corner, uint64_t flags, uint64_t elapsed,
                                 uint64_t countdown, float level, NSString *title, NSString *subtitle, NSString *url) {
    pthread_mutex_lock(&g_capsule_seq_lock);
    uint64_t latest = g_capsule_seq, close_seq = g_capsule_close_seq;
    pthread_mutex_unlock(&g_capsule_seq_lock);
    if (seq < latest) return;
    if (close_seq > g_capsule_applied_close_seq) { capsule_close_on_main(close_seq); if (close_seq > seq) return; }
    if (kind > 6) kind = 0;
    if (kind == 0) { [g_capsule hideCapsule]; return; }
    if (!g_capsule) g_capsule = [[HexMeetingCapsule alloc] init];
    [g_capsule applyKind:kind corner:corner flags:flags elapsed:elapsed countdown:countdown level:level title:title subtitle:subtitle url:url];
}
uint64_t hex_mac_meeting_capsule_update(uint64_t kind, uint64_t corner, uint64_t flags, uint64_t elapsed_sec,
                                        uint64_t countdown_sec, float level, const uint8_t *title, uint64_t title_len,
                                        const uint8_t *subtitle, uint64_t subtitle_len, const uint8_t *url, uint64_t url_len) {
    if (!NSApp) return 0;
    @autoreleasepool {
        NSString *t = cap_string(title, title_len), *s = cap_string(subtitle, subtitle_len), *u = cap_string(url, url_len);
        pthread_mutex_lock(&g_capsule_seq_lock); uint64_t seq = ++g_capsule_seq; pthread_mutex_unlock(&g_capsule_seq_lock);
        if ([NSThread isMainThread]) capsule_apply_update(seq, kind, corner, flags, elapsed_sec, countdown_sec, level, t, s, u);
        else dispatch_async(dispatch_get_main_queue(), ^{ capsule_apply_update(seq, kind, corner, flags, elapsed_sec, countdown_sec, level, t, s, u); });
    }
    return 1;
}
uint64_t hex_mac_meeting_capsule_poll(void) {
    uint64_t out = 0;
    pthread_mutex_lock(&g_capsule_ring_lock);
    if (g_capsule_ring_w != g_capsule_ring_r) { out = (uint64_t)g_capsule_ring[g_capsule_ring_r % CAPSULE_RING_CAP]; g_capsule_ring_r++; }
    pthread_mutex_unlock(&g_capsule_ring_lock);
    return out;
}
uint64_t hex_mac_meeting_capsule_close(void) {
    pthread_mutex_lock(&g_capsule_seq_lock); uint64_t seq = ++g_capsule_seq; g_capsule_close_seq = seq; pthread_mutex_unlock(&g_capsule_seq_lock);
    if ([NSThread isMainThread]) capsule_close_on_main(seq);
    else dispatch_async(dispatch_get_main_queue(), ^{
        pthread_mutex_lock(&g_capsule_seq_lock); uint64_t latest = g_capsule_seq; pthread_mutex_unlock(&g_capsule_seq_lock);
        if (seq >= latest) capsule_close_on_main(seq);
    });
    return 1;
}

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_meeting_capsule(uint64_t kind, BOOL expanded, BOOL dark, uint64_t flags,
                                 uint64_t elapsed_sec, uint64_t countdown_sec,
                                 float level, double phase,
                                 NSString *title, NSString *subtitle, NSString *url) {
    NSString *t = title ?: @"", *s = subtitle ?: @"", *u = url ?: @"";
    NSSize sz = cap_compute_size(kind, expanded, flags, elapsed_sec, t, s);
    HexCapsuleSurfaceView *v = [[HexCapsuleSurfaceView alloc] initWithFrame:NSMakeRect(0, 0, sz.width, sz.height)];
    v.snapshotMode = YES; v.kind = kind; v.corner = 1; v.flags = (kind == 2) ? (flags & kCapFlagOfferMask) : (flags & kCapFlagMask); v.expanded = expanded;
    v.targetSize = sz; v.animSize = sz; v.animRadius = kCapRadius; v.animScale = 1.0; v.animPresence = 1.0;
    v.forceDarkSet = YES; v.forceDark = dark; v.elapsedSec = elapsed_sec;
    v.countdownSec = countdown_sec; v.countdownRem = (double)countdown_sec; v.stayPast = 0.0;
    v.titleText = t; v.subtitleText = s; v.urlText = u;
    BOOL effDark = (kind == 1 || kind == 5) ? YES : dark;
    v.appearance = [NSAppearance appearanceNamed:(effDark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua)];
    if (kind == 1) {
        CGFloat fw = sz.width - kCapRestPl - kCapRestPx - kCapMeterGap - cap_timer_width(elapsed_sec);
        v.animFieldW = fw;
        float lv = (flags & (kCapFlagPaused | kCapFlagMuted)) ? 0.0f : cap_clamp_level(level);
        hex_wave_seed_fixture([v waveScope], (float)fw, true, lv, phase);
    }
    v.layer.contentsScale = 2.0;
    NSView *wrap = [[NSView alloc] initWithFrame:v.bounds];
    wrap.wantsLayer = YES; wrap.layer.backgroundColor = nil; wrap.layer.opaque = NO; wrap.layer.contentsScale = 2.0;
    wrap.appearance = v.appearance;
    [wrap addSubview:v];
    v.needsDisplay = YES; [v.layer setNeedsDisplay]; [wrap displayIfNeeded]; [v.layer displayIfNeeded];
    return wrap;
}
#endif