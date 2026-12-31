// Blood Hex Meetings floating capsule panel v2 (non-activating, never steals focus).
// Always dark glass with shared HexGlassRim (Option A: 11-bar split meter, left-docked Sanguine).
// C-ABI surface: hex_mac_meeting_capsule_update / levels / poll / close.

#import "hex_host.h"
#include "meeting_capsule_anim.h"
#import <AppKit/AppKit.h>
#import <QuartzCore/CADisplayLink.h>
#import <QuartzCore/QuartzCore.h>
#import <dispatch/dispatch.h>
#include <math.h>
#include <pthread.h>

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_meeting_capsule(uint64_t kind, BOOL expanded, BOOL dark, uint64_t flags,
                                 uint64_t elapsed_sec, uint64_t countdown_sec,
                                 float level, double phase,
                                 NSString *title, NSString *subtitle, NSString *url);
#endif

#import "meeting_capsule_views.h"

#define CAPSULE_RING_CAP 32u
static pthread_mutex_t g_capsule_ring_lock = PTHREAD_MUTEX_INITIALIZER;
static uint32_t g_capsule_ring[CAPSULE_RING_CAP];
static uint32_t g_capsule_ring_w = 0;
static uint32_t g_capsule_ring_r = 0;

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
    CapThrow _throw;
}
@property (nonatomic, strong) HexCapsulePanel *panel;
@property (nonatomic, strong) HexCapsuleSurfaceView *surface;
@property (nonatomic, strong) id displayLink, mouseLocal, mouseGlobal;
@property (nonatomic, strong) HexCapLinkProxy *linkProxy;
@property (nonatomic, assign) int linkTier;
@property (nonatomic, assign) double stayLeft, hoverExitDeadline;
@property (nonatomic, assign) CFTimeInterval lastTickTime, elapsedBaseTime, countdownBaseTime, stayResumeTime;
@property (nonatomic, assign) uint64_t kind, corner, flags, elapsedBaseSec, countdownBaseSec;
@property (nonatomic, assign) BOOL expanded, pinnedExpanded, exiting, stageMoving;
@property (nonatomic, assign) BOOL elapsedValid, countdownValid, stayRunning;
@property (nonatomic, assign) BOOL hasDualLevels, suppressHoverUntilExit, recordClicked;
@property (nonatomic, assign) NSSize contentSize, boxSize;
@property (nonatomic, weak) NSScreen *glideScreen;
@property (nonatomic, copy) NSString *titleText, *subtitleText, *urlText;
- (void)applyLevelsMic:(float)mic sys:(float)sys;
@end

@implementation HexMeetingCapsule
- (instancetype)init {
    self = [super init];
    if (!self) return nil;
    _titleText = @"";
    _subtitleText = @"";
    _urlText = @"";
    _contentSize = NSMakeSize(120.0, MB_REST_H);
    _boxSize = _contentSize;
    NSSize ws = NSMakeSize(_boxSize.width + 2.0 * MB_PAD_X, _boxSize.height + MB_PAD_TOP + MB_PAD_BOT);
    NSWindowStyleMask mask = NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel;
    HexCapsulePanel *panel = [[HexCapsulePanel alloc] initWithContentRect:NSMakeRect(16.0, 800.0, ws.width, ws.height)
                                                                styleMask:mask
                                                                  backing:NSBackingStoreBuffered
                                                                    defer:NO];
    panel.becomesKeyOnlyIfNeeded = YES;
    panel.level = NSFloatingWindowLevel;
    hg_overlay_apply_sharing(panel);
    panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces
        | NSWindowCollectionBehaviorStationary
        | NSWindowCollectionBehaviorFullScreenAuxiliary
        | NSWindowCollectionBehaviorIgnoresCycle;
    panel.opaque = NO;
    panel.backgroundColor = NSColor.clearColor;
    panel.hasShadow = NO;
    panel.hidesOnDeactivate = NO;
    panel.releasedWhenClosed = NO;
    panel.movableByWindowBackground = NO;
    panel.acceptsMouseMovedEvents = YES;
    // All v2 states are dark glass, even in macOS light mode.
    panel.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];

    HexCapsuleSurfaceView *surface = [[HexCapsuleSurfaceView alloc] initWithFrame:NSMakeRect(0.0, 0.0, ws.width, ws.height)];
    surface.delegate = self;
    surface.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [surface installGlass:YES];
    panel.contentView = surface;
    _panel = panel;
    _surface = surface;

    HexCapLinkProxy *proxy = [[HexCapLinkProxy alloc] init];
    proxy.target = self;
    proxy.action = @selector(onDisplayLink:);
    CADisplayLink *dl = [panel displayLinkWithTarget:proxy selector:@selector(tick:)];
    dl.paused = YES;
    [dl addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    _linkProxy = proxy;
    _displayLink = dl;
    cap_throw_reset(&_throw);
    return self;
}

- (void)installPointerMonitors {
    if (_mouseLocal || _mouseGlobal) return;
    __weak HexMeetingCapsule *ws = self;
    NSEventMask m = NSEventMaskMouseMoved | NSEventMaskLeftMouseDragged | NSEventMaskLeftMouseUp;
    _mouseLocal = [NSEvent addLocalMonitorForEventsMatchingMask:m handler:^NSEvent *(NSEvent *e) { [ws syncPointer]; return e; }];
    _mouseGlobal = [NSEvent addGlobalMonitorForEventsMatchingMask:m handler:^(NSEvent *e) { (void)e; [ws syncPointer]; }];
}

- (void)removePointerMonitors {
    if (_mouseLocal) { [NSEvent removeMonitor:_mouseLocal]; _mouseLocal = nil; }
    if (_mouseGlobal) { [NSEvent removeMonitor:_mouseGlobal]; _mouseGlobal = nil; }
}

- (void)syncPointer {
    if (!_panel.isVisible || _exiting || _kind == MC_KIND_HIDDEN || _surface.dragging) return;
    NSPoint screenPt = NSEvent.mouseLocation;
    if (!NSPointInRect(screenPt, _panel.frame)) {
        if (_surface.pointerInside || _surface.pointerInTarget || _surface.hoveredTag != 0) {
            [_surface handlePointerOutside];
        }
        return;
    }
    NSPoint winPt = [_panel convertPointFromScreen:screenPt];
    [_surface handlePointerAt:[_surface convertPoint:winPt fromView:nil]];
}

- (void)dealloc {
    [self removePointerMonitors];
    [(CADisplayLink *)_displayLink invalidate];
    _displayLink = nil;
}

- (uint64_t)currentElapsedAt:(CFTimeInterval)now {
    if (_kind == MC_KIND_SAVED || !_elapsedValid) return _elapsedBaseSec;
    // Paused audio is stored as silence, so wall time stays the recording's time.
    double dt = fmax(0.0, now - _elapsedBaseTime);
    uint64_t extra = (uint64_t)floor(dt);
    return (extra > UINT64_MAX - _elapsedBaseSec) ? UINT64_MAX : (_elapsedBaseSec + extra);
}

- (double)currentCountdownRemAt:(CFTimeInterval)now {
    if (!_countdownValid || _countdownBaseSec == 0) return 0.0;
    return fmax(0.0, (double)_countdownBaseSec - fmax(0.0, now - _countdownBaseTime));
}

- (double)currentStayLeftAt:(CFTimeInterval)now {
    double spent = _stayRunning ? fmax(0.0, now - _stayResumeTime) : 0.0;
    return fmax(0.0, fmin(MB_READY_STAY, _stayLeft - spent));
}

- (NSPoint)currentPillScreenOrigin {
    NSRect wf = _panel.frame;
    NSSize ps = NSMakeSize(_surface->stage.w.x, _surface->stage.h.x);
    NSRect pr = cap_pill_in_bounds(wf.size, ps, _corner, NO);
    return NSMakePoint(wf.origin.x + pr.origin.x, wf.origin.y + wf.size.height - NSMaxY(pr));
}

- (int)desiredLinkTier {
    int mode = [_surface activeMode];
    BOOL hasCd = (_kind == MC_KIND_CALL_ENDED && _countdownBaseSec > 0 && _surface.countdownRem > 0.0);
    BOOL stay = (_kind == MC_KIND_SAVED && _stayRunning && _surface.stayLeft > 0.0);
    const HexRimMotion *rim = _surface->shell->metalRim ? &_surface->rim : NULL;
    int rimSt = rim ? _surface->rimStatus : HEX_RIM_STILL;
    return mb_frame_tier(_stageMoving, _throw.gliding, _exiting, _hoverExitDeadline > 0.0,
                         mode, hg_reduce_motion(), _surface->meterActive, _surface->act,
                         rimSt, rim, hasCd, stay);
}

- (void)syncDisplayLink {
    CADisplayLink *dl = (CADisplayLink *)_displayLink;
    if (!dl) return;
    int tier = [self desiredLinkTier];
    if (tier == MB_TIER_NONE) {
        dl.paused = YES;
        _linkTier = MB_TIER_NONE;
        _lastTickTime = 0.0;
        return;
    }
    if (tier != _linkTier) {
        if (tier == MB_TIER_FAST) {
            dl.preferredFrameRateRange = CAFrameRateRangeMake(60.0f, 120.0f, 120.0f);
        } else {
            dl.preferredFrameRateRange = CAFrameRateRangeMake(24.0f, 30.0f, 30.0f);
        }
        _linkTier = tier;
    }
    if (dl.paused) {
        _lastTickTime = 0.0;
        dl.paused = NO;
    }
}

- (void)syncPanelFrameAllowShrink:(BOOL)allowShrink forceScreen:(NSScreen *)forcedScreen {
    if (_surface.dragging || _throw.gliding) return;
    NSScreen *screen = forcedScreen;
    if (!screen) {
        if (_panel.isVisible) {
            screen = cap_screen_at(NSMakePoint(NSMidX(_panel.frame), NSMidY(_panel.frame)));
        } else {
            screen = [NSScreen mainScreen] ?: [NSScreen screens].firstObject;
        }
    }
    if (!screen) return;
    NSRect vf = screen.visibleFrame;
    CGFloat maxW = fmax(160.0, vf.size.width - 2.0 * MB_SCREEN_INSET);
    CGFloat cw = fmin(_contentSize.width, maxW);
    CGFloat ch = _contentSize.height;
    CGFloat aw = fmin(ceil(_surface->stage.w.x), maxW);
    CGFloat ah = ceil(_surface->stage.h.x);
    CGFloat needW = allowShrink ? cw : fmax(_boxSize.width, fmax(cw, aw));
    CGFloat needH = allowShrink ? ch : fmax(_boxSize.height, fmax(ch, ah));
    if (!_panel.isVisible) {
        needW = cw;
        needH = ch;
    }
    if (needW > maxW) needW = maxW;
    NSSize nextBox = NSMakeSize(needW, needH);
    NSSize winSize = NSMakeSize(nextBox.width + 2.0 * MB_PAD_X, nextBox.height + MB_PAD_TOP + MB_PAD_BOT);
    NSSize pill = _surface->stage.w.x > 1.0 ? NSMakeSize(_surface->stage.w.x, _surface->stage.h.x) : NSMakeSize(cw, ch);
    NSPoint pillCorner = cap_corner_origin(_corner & 3u, pill, vf);
    NSPoint winOrigin = cap_win_origin_for_pill(pillCorner, winSize, pill, _corner & 3u);
    NSRect target = NSMakeRect(round(winOrigin.x), round(winOrigin.y), winSize.width, winSize.height);
    _boxSize = nextBox;
    NSRect cur = _panel.frame;
    if (_panel.isVisible && fabs(cur.origin.x - target.origin.x) <= 0.1
        && fabs(cur.origin.y - target.origin.y) <= 0.1
        && fabs(cur.size.width - target.size.width) <= 0.1
        && fabs(cur.size.height - target.size.height) <= 0.1) {
        return;
    }
    hg_quiet(^{
        [_panel setFrame:target display:_panel.isVisible];
        _surface.frame = NSMakeRect(0.0, 0.0, winSize.width, winSize.height);
        [_surface syncShell];
    });
}

- (void)finishExit {
    _exiting = NO;
    _stageMoving = NO;
    _kind = MC_KIND_HIDDEN;
    _expanded = NO;
    _pinnedExpanded = NO;
    _elapsedValid = NO;
    _countdownValid = NO;
    _stayRunning = NO;
    _hasDualLevels = NO;
    _suppressHoverUntilExit = NO;
    _recordClicked = NO;
    _flags = 0;
    _hoverExitDeadline = 0.0;
    _surface.kind = MC_KIND_HIDDEN;
    mb_stage_reset(&_surface->stage);
    _surface->rim = hex_rim_at_rest(false);
    _surface->act = 0.0;
    _surface->rimStatus = HEX_RIM_STILL;
    _surface->meterActive = NO;
    [_surface->shell->metalRim hide];
    cap_throw_reset(&_throw);
    [self removePointerMonitors];
    [_panel orderOut:nil];
    _panel.alphaValue = 1.0;
    [self syncDisplayLink];
}

- (void)onDisplayLink:(id)sender {
    if (_kind == MC_KIND_HIDDEN) {
        [self syncDisplayLink];
        return;
    }
    CFTimeInterval ts = CACurrentMediaTime();
    CADisplayLink *dl = (CADisplayLink *)sender;
    if (dl && dl.targetTimestamp > 0.0) ts = dl.targetTimestamp;
    double dt = (_lastTickTime > 0.0 && ts > _lastTickTime)
        ? fmin(0.05, fmax(1.0 / 240.0, ts - _lastTickTime))
        : (1.0 / 120.0);
    _lastTickTime = ts;
    CFTimeInterval now = CACurrentMediaTime();

    if (_hoverExitDeadline > 0.0 && now >= _hoverExitDeadline) {
        _hoverExitDeadline = 0.0;
        if (!_surface.pointerInside && !_pinnedExpanded && _kind == MC_KIND_RECORDING && _expanded) {
            _expanded = NO;
            [self pushSurfaceStateAt:now];
        }
    }

    BOOL wasMoving = _stageMoving;
    BOOL wasMeter = _surface->meterActive;
    double wasAct = _surface->act;
    _stageMoving = [_surface stepBy:dt reduced:hg_reduce_motion()];
    if (_exiting && mb_stage_gone(&_surface->stage)) {
        [self finishExit];
        return;
    }

    BOOL needInk = _stageMoving || wasMoving || _surface->meterActive || wasMeter || _surface->act > 0.0 || wasAct > 0.0;
    if (_kind == MC_KIND_RECORDING && !_exiting) {
        uint64_t el = [self currentElapsedAt:now];
        if (el != _surface.elapsedSec) {
            _surface.elapsedSec = el;
            needInk = YES;
            NSSize need = mb_compute_size(MC_KIND_RECORDING, _expanded, _flags, el, NO, _titleText, _subtitleText, _urlText);
            if (fabs(need.width - _contentSize.width) > 0.1) {
                _contentSize = need;
                _surface.targetSize = need;
                _stageMoving = YES;
                [self syncPanelFrameAllowShrink:NO forceScreen:nil];
            }
        }
    } else if (_kind == MC_KIND_CALL_ENDED) {
        _surface.countdownRem = [self currentCountdownRemAt:now];
        needInk = YES;
    } else if (_kind == MC_KIND_SAVED) {
        _surface.stayLeft = [self currentStayLeftAt:now];
        needInk = YES;
    }

    if (_throw.gliding) {
        NSSize ps = NSMakeSize(_surface->stage.w.x, _surface->stage.h.x);
        if (_glideScreen) {
            NSPoint dst = cap_corner_origin(_throw.target_corner, ps, _glideScreen.visibleFrame);
            _throw.tx = (float)dst.x;
            _throw.ty = (float)dst.y;
        }
        BOOL still = cap_throw_step_glide(&_throw, (float)dt);
        NSPoint wo = cap_win_origin_for_pill(NSMakePoint(_throw.x, _throw.y), _panel.frame.size, ps, _corner);
        [_panel setFrameOrigin:NSMakePoint(round(wo.x), round(wo.y))];
        if (!still) {
            uint64_t nc = _throw.target_corner & 3u;
            BOOL changed = (nc != _corner);
            _corner = nc;
            _surface.corner = nc;
            [self syncPanelFrameAllowShrink:!_stageMoving forceScreen:nil];
            if (changed) {
                needInk = YES;
                capsule_push_action((uint32_t)(100u + nc));
            }
        }
    } else if (!_stageMoving && wasMoving && !_exiting) {
        [self syncPanelFrameAllowShrink:YES forceScreen:nil];
    }

    [_surface syncShell];
    if (wasMoving || _stageMoving) [self syncPointer];
    if (needInk) [_surface markInkDirty];
    [self syncDisplayLink];
}

- (void)pushSurfaceStateAt:(CFTimeInterval)now {
    uint64_t el = [self currentElapsedAt:now];
    double cd = [self currentCountdownRemAt:now];
    _surface.kind = _kind;
    _surface.corner = _corner;
    _surface.flags = _flags;
    _surface.expanded = _expanded;
    _surface.elapsedSec = el;
    _surface.countdownSec = _countdownBaseSec;
    _surface.countdownRem = cd;
    _surface.stayLeft = (_kind == MC_KIND_SAVED) ? [self currentStayLeftAt:now] : MB_READY_STAY;
    _surface.titleText = _titleText;
    _surface.subtitleText = _subtitleText;
    _surface.urlText = _urlText;
    BOOL hasCd = (cd > 0.0 || _countdownBaseSec > 0);
    _contentSize = mb_compute_size(_kind, _expanded, _flags, el, hasCd, _titleText, _subtitleText, _urlText);
    _surface.targetSize = _contentSize;
}

- (void)applyLevelsMic:(float)mic sys:(float)sys {
    if (_exiting || (_kind != MC_KIND_RECORDING && _kind != MC_KIND_CALL_ENDED)) return;
    _hasDualLevels = YES;
    BOOL paused = (_flags & kCapFlagPaused) != 0;
    BOOL muted = (_flags & kCapFlagMuted) != 0;
    float m = (paused || muted) ? 0.0f : cap_clamp_level(mic);
    float s = paused ? 0.0f : cap_clamp_level(sys);
    hg_meter_feed(&_surface->you, m);
    hg_meter_feed(&_surface->call, s);
    if (m > 0.0005f || s > 0.0005f) {
        _surface->meterActive = YES;
        [self syncDisplayLink];
    }
}

- (void)applyKind:(uint64_t)kind corner:(uint64_t)corner flags:(uint64_t)flags elapsed:(uint64_t)elapsed
        countdown:(uint64_t)countdown level:(float)level title:(NSString *)title
         subtitle:(NSString *)subtitle url:(NSString *)url {
    uint64_t nc = corner & 3u;
    uint64_t nf = (kind == MC_KIND_RECORDING || kind == MC_KIND_SAVED)
        ? (flags & kCapFlagMask)
        : ((kind == MC_KIND_OFFER) ? (flags & kCapFlagOfferMask) : 0u);
    NSString *nt = title ?: @"";
    NSString *ns = subtitle ?: @"";
    NSString *nu = url ?: @"";
    float lv = cap_clamp_level(level);

    // Fast path for steady recording ticks (level + 1 Hz clock).
    if (!_exiting && _kind == kind && kind == MC_KIND_RECORDING && _panel.isVisible
        && _corner == nc && _flags == nf && _elapsedValid
        && [nt isEqualToString:_titleText] && [ns isEqualToString:_subtitleText] && [nu isEqualToString:_urlText]) {
        if (!_hasDualLevels) {
            BOOL paused = (nf & kCapFlagPaused) != 0;
            BOOL muted = (nf & kCapFlagMuted) != 0;
            float m = (paused || muted) ? 0.0f : lv;
            hg_meter_feed(&_surface->you, m);
            if (m > 0.0005f) _surface->meterActive = YES;
        }
        if (elapsed != _elapsedBaseSec) {
            CGFloat oldCw = mb_clock_w(_elapsedBaseSec);
            CGFloat newCw = mb_clock_w(elapsed);
            _elapsedBaseSec = elapsed;
            _elapsedBaseTime = CACurrentMediaTime();
            _surface.elapsedSec = elapsed;
            if (oldCw != newCw) {
                _contentSize = mb_compute_size(MC_KIND_RECORDING, _expanded, _flags, elapsed, NO, _titleText, _subtitleText, _urlText);
                _surface.targetSize = _contentSize;
                _stageMoving = YES;
                [self syncPanelFrameAllowShrink:NO forceScreen:nil];
            }
            [_surface markInkDirty];
        }
        [self syncDisplayLink];
        return;
    }

    CFTimeInterval now = CACurrentMediaTime();
    BOOL reduced = hg_reduce_motion();
    BOOL wasHidden = (!_panel.isVisible || _kind == MC_KIND_HIDDEN);
    BOOL kindChanged = (_kind != kind) || _exiting;
    uint64_t prevKind = _kind;
    _exiting = NO;
    _hoverExitDeadline = 0.0;

    if (kindChanged || (kind == MC_KIND_OFFER && ![nt isEqualToString:_titleText])) {
        if (!kindChanged && kind == MC_KIND_OFFER && _expanded) {
            capsule_push_action(kCapTagOfferCancel);
        }
        _expanded = NO;
        _pinnedExpanded = NO;
        [_surface cancelDrag];
        cap_throw_reset(&_throw);
        if (kind == MC_KIND_RECORDING) {
            _surface->you = (HgMeter){ 0 };
            _surface->call = (HgMeter){ 0 };
            _hasDualLevels = NO;
            // Clicking Record must not auto-open the card under the resting pointer.
            _suppressHoverUntilExit = _recordClicked || _surface.pointerInside;
            _recordClicked = NO;
            BOOL paused = (nf & kCapFlagPaused) != 0;
            if (!paused && !reduced && prevKind != MC_KIND_CALL_ENDED) {
                hex_rim_launch(&_surface->rim);
                _surface->act = 1.0;
            }
        } else {
            _suppressHoverUntilExit = NO;
            if (kind != MC_KIND_OFFER && kind != MC_KIND_REMINDER) _recordClicked = NO;
        }
        if (kind == MC_KIND_SAVED) {
            _stayLeft = MB_READY_STAY;
            _stayResumeTime = now;
            _stayRunning = !_surface.pointerInside;
            hex_rim_sent(&_surface->rim);
        }
    }

    _kind = kind;
    _corner = nc;
    _flags = nf;
    if (!_hasDualLevels && (kind == MC_KIND_RECORDING || kind == MC_KIND_CALL_ENDED)) {
        BOOL paused = (nf & kCapFlagPaused) != 0;
        BOOL muted = (nf & kCapFlagMuted) != 0;
        hg_meter_feed(&_surface->you, (paused || muted) ? 0.0 : lv);
    }
    if (kindChanged || !_elapsedValid || elapsed != _elapsedBaseSec) {
        _elapsedBaseSec = elapsed;
        _elapsedBaseTime = now;
        _elapsedValid = YES;
    }
    if (kindChanged || !_countdownValid || countdown != _countdownBaseSec) {
        _countdownBaseSec = countdown;
        _countdownBaseTime = now;
        _countdownValid = YES;
    }
    _titleText = [nt copy];
    _subtitleText = [ns copy];
    _urlText = [nu copy];
    [self pushSurfaceStateAt:now];

    if (wasHidden || !_surface->stage.initialized) {
        if (kind != MC_KIND_RECORDING && kind != MC_KIND_SAVED) {
            BOOL sang = (kind == MC_KIND_CALL_ENDED || kind == MC_KIND_SAVING);
            _surface->rim = hex_rim_at_rest(sang);
        }
        mb_stage_enter(&_surface->stage, _contentSize.width, _contentSize.height, reduced);
        [_surface aimControls];
        _stageMoving = YES;
        [self syncPanelFrameAllowShrink:YES forceScreen:nil];
        _panel.alphaValue = 0.0;
        [_surface syncShell];
        [_surface markInkDirty];
        [_panel orderFrontRegardless];
        [self installPointerMonitors];
    } else {
        mb_stage_retarget(&_surface->stage, _contentSize.width, _contentSize.height);
        [_surface aimControls];
        _stageMoving = YES;
        [self syncPanelFrameAllowShrink:NO forceScreen:nil];
        [_surface syncShell];
        [_surface markInkDirty];
    }
    [self syncDisplayLink];
}

- (void)setRecordingExpanded:(BOOL)exp {
    if (_kind != MC_KIND_RECORDING || _exiting || _expanded == exp) return;
    _expanded = exp;
    _hoverExitDeadline = 0.0;
    [self pushSurfaceStateAt:CACurrentMediaTime()];
    mb_stage_retarget(&_surface->stage, _contentSize.width, _contentSize.height);
    [_surface aimControls];
    _stageMoving = YES;
    [self syncPanelFrameAllowShrink:NO forceScreen:nil];
    [_surface markInkDirty];
    [self syncDisplayLink];
}

- (void)capsuleSurfaceControlTouched {
    if (_exiting || _kind == MC_KIND_HIDDEN) return;
    _stageMoving = YES;
    [self syncDisplayLink];
}

- (void)capsuleSurfaceHoverChanged:(BOOL)inside {
    if (_exiting) return;
    if (!inside) _suppressHoverUntilExit = NO;
    if (_kind == MC_KIND_RECORDING && !_surface.dragging) {
        if (inside) {
            _hoverExitDeadline = 0.0;
            if (!_suppressHoverUntilExit) [self setRecordingExpanded:YES];
        } else if (!_pinnedExpanded && _expanded) {
            if (_surface.pointerInTarget && fabs(_surface->stage.h.x - _contentSize.height) > 2.0) {
                _hoverExitDeadline = CACurrentMediaTime() + 0.08;
                [self syncDisplayLink];
            } else {
                [self setRecordingExpanded:NO];
            }
        }
    } else if (_kind == MC_KIND_SAVED) {
        CFTimeInterval now = CACurrentMediaTime();
        if (inside && _stayRunning) {
            _stayLeft = [self currentStayLeftAt:now];
            _stayRunning = NO;
        } else if (!inside && !_stayRunning) {
            _stayResumeTime = now;
            _stayRunning = YES;
        }
        _surface.stayLeft = [self currentStayLeftAt:now];
        [_surface markInkDirty];
        [self syncDisplayLink];
    }
}

- (void)capsuleSurfaceClickedBackground {
    if (_exiting) return;
    if (_kind != MC_KIND_RECORDING) {
        [self syncPanelFrameAllowShrink:!_stageMoving forceScreen:nil];
        return;
    }
    _suppressHoverUntilExit = NO;
    _pinnedExpanded = !_expanded;
    [self setRecordingExpanded:_pinnedExpanded];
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
    NSSize ps = NSMakeSize(_surface->stage.w.x, _surface->stage.h.x);
    NSPoint curMid = NSMakePoint(po.x + ps.width * 0.5, po.y + ps.height * 0.5);
    NSPoint predMid = NSMakePoint(curMid.x + cdx, curMid.y + cdy);
    NSScreen *curScreen = cap_screen_at(curMid);
    NSScreen *dstScreen = cap_screen_at(predMid);
    if (!dstScreen) return;
    uint64_t bestCorner = 0;
    CGFloat bestD = CGFLOAT_MAX;
    NSPoint bestOrigin = NSZeroPoint;
    for (uint64_t i = 0; i < 4; i++) {
        NSPoint o = cap_corner_origin(i, ps, dstScreen.visibleFrame);
        CGFloat dx = (o.x + ps.width * 0.5) - predMid.x;
        CGFloat dy = (o.y + ps.height * 0.5) - predMid.y;
        CGFloat d = dx * dx + dy * dy;
        if (d < bestD) {
            bestD = d;
            bestCorner = i;
            bestOrigin = o;
        }
    }
    if (hg_reduce_motion() || dstScreen != curScreen) {
        BOOL changed = (bestCorner != _corner);
        _corner = bestCorner;
        _surface.corner = bestCorner;
        [self syncPanelFrameAllowShrink:!_stageMoving forceScreen:dstScreen];
        if (changed) {
            [_surface markInkDirty];
            capsule_push_action((uint32_t)(100u + bestCorner));
        }
    } else {
        _glideScreen = dstScreen;
        cap_throw_start_glide(&_throw, (float)po.x, (float)po.y, vx, vy,
                              (float)bestOrigin.x, (float)bestOrigin.y, bestCorner);
        [self syncDisplayLink];
    }
}

- (void)setOfferMoreOpen:(BOOL)open {
    if (_kind != MC_KIND_OFFER || _exiting || _expanded == open) return;
    _expanded = open;
    [_surface cancelDrag];
    [self pushSurfaceStateAt:CACurrentMediaTime()];
    mb_stage_retarget(&_surface->stage, _contentSize.width, _contentSize.height);
    [_surface aimControls];
    _stageMoving = YES;
    [self syncPanelFrameAllowShrink:NO forceScreen:nil];
    [_surface markInkDirty];
    [self syncDisplayLink];
}

- (void)capsuleSurfaceAction:(uint32_t)tag {
    if (_exiting) return;
    if (tag == kCapTagRecord) _recordClicked = YES;
    if (_kind == MC_KIND_OFFER && tag == kCapTagOfferMore) {
        [self setOfferMoreOpen:YES];
        capsule_push_action(tag);
        return;
    }
    if (_kind == MC_KIND_OFFER && tag == kCapTagOfferCancel) {
        [self setOfferMoreOpen:NO];
        capsule_push_action(tag);
        return;
    }
    if (tag > 0) capsule_push_action(tag);
}

- (void)hideCapsule {
    [_surface cancelDrag];
    _surface.pointerInside = NO;
    _surface.pointerInTarget = NO;
    _hoverExitDeadline = 0.0;
    _suppressHoverUntilExit = NO;
    cap_throw_reset(&_throw);
    if (_kind == MC_KIND_HIDDEN) return;
    if (!_panel.isVisible) {
        [self finishExit];
        return;
    }
    // Pill-first droplet exit with no red ember, so leaving never looks like recording.
    _exiting = YES;
    _surface->stage.reduced = hg_reduce_motion();
    mb_stage_leave(&_surface->stage);
    [_surface aimControls];
    _stageMoving = YES;
    [self syncDisplayLink];
}

- (void)closeCapsule {
    [_surface cancelDrag];
    [(CADisplayLink *)_displayLink invalidate];
    _displayLink = nil;
    _linkProxy = nil;
    [self finishExit];
}
@end

static HexMeetingCapsule *g_capsule = nil;
static pthread_mutex_t g_capsule_seq_lock = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_capsule_seq = 0;
static uint64_t g_capsule_close_seq = 0;
static uint64_t g_capsule_applied_close_seq = 0;

static void capsule_close_on_main(uint64_t close_seq) {
    if (g_capsule) {
        [g_capsule closeCapsule];
        g_capsule = nil;
    }
    if (close_seq > g_capsule_applied_close_seq) g_capsule_applied_close_seq = close_seq;
}

static void capsule_apply_update(uint64_t seq, uint64_t kind, uint64_t corner, uint64_t flags, uint64_t elapsed,
                                 uint64_t countdown, float level, NSString *title, NSString *subtitle, NSString *url) {
    pthread_mutex_lock(&g_capsule_seq_lock);
    uint64_t latest = g_capsule_seq;
    uint64_t close_seq = g_capsule_close_seq;
    pthread_mutex_unlock(&g_capsule_seq_lock);
    if (seq < latest) return;
    if (close_seq > g_capsule_applied_close_seq) {
        capsule_close_on_main(close_seq);
        if (close_seq > seq) return;
    }
    if (!mb_kind_valid(kind)) kind = MC_KIND_HIDDEN;
    if (kind == MC_KIND_HIDDEN) {
        [g_capsule hideCapsule];
        return;
    }
    if (!g_capsule) g_capsule = [[HexMeetingCapsule alloc] init];
    [g_capsule applyKind:kind corner:corner flags:flags elapsed:elapsed countdown:countdown
                   level:level title:title subtitle:subtitle url:url];
}

uint64_t hex_mac_meeting_capsule_update(uint64_t kind, uint64_t corner, uint64_t flags, uint64_t elapsed_sec,
                                        uint64_t countdown_sec, float level, const uint8_t *title, uint64_t title_len,
                                        const uint8_t *subtitle, uint64_t subtitle_len, const uint8_t *url, uint64_t url_len) {
    if (!NSApp) return 0;
    @autoreleasepool {
        NSString *t = cap_string(title, title_len);
        NSString *s = cap_string(subtitle, subtitle_len);
        NSString *u = cap_string(url, url_len);
        pthread_mutex_lock(&g_capsule_seq_lock);
        uint64_t seq = ++g_capsule_seq;
        pthread_mutex_unlock(&g_capsule_seq_lock);
        if ([NSThread isMainThread]) {
            capsule_apply_update(seq, kind, corner, flags, elapsed_sec, countdown_sec, level, t, s, u);
        } else {
            dispatch_async(dispatch_get_main_queue(), ^{
                capsule_apply_update(seq, kind, corner, flags, elapsed_sec, countdown_sec, level, t, s, u);
            });
        }
    }
    return 1;
}

uint64_t hex_mac_meeting_capsule_levels(float mic, float sys) {
    if (!NSApp) return 0;
    if ([NSThread isMainThread]) {
        [g_capsule applyLevelsMic:mic sys:sys];
    } else {
        dispatch_async(dispatch_get_main_queue(), ^{
            [g_capsule applyLevelsMic:mic sys:sys];
        });
    }
    return 1;
}

uint64_t hex_mac_meeting_capsule_poll(void) {
    uint64_t out = 0;
    pthread_mutex_lock(&g_capsule_ring_lock);
    if (g_capsule_ring_w != g_capsule_ring_r) {
        out = (uint64_t)g_capsule_ring[g_capsule_ring_r % CAPSULE_RING_CAP];
        g_capsule_ring_r++;
    }
    pthread_mutex_unlock(&g_capsule_ring_lock);
    return out;
}

uint64_t hex_mac_meeting_capsule_close(void) {
    pthread_mutex_lock(&g_capsule_seq_lock);
    uint64_t seq = ++g_capsule_seq;
    g_capsule_close_seq = seq;
    pthread_mutex_unlock(&g_capsule_seq_lock);
    if ([NSThread isMainThread]) {
        capsule_close_on_main(seq);
    } else {
        dispatch_async(dispatch_get_main_queue(), ^{
            pthread_mutex_lock(&g_capsule_seq_lock);
            uint64_t latest = g_capsule_seq;
            pthread_mutex_unlock(&g_capsule_seq_lock);
            if (seq >= latest) capsule_close_on_main(seq);
        });
    }
    return 1;
}
