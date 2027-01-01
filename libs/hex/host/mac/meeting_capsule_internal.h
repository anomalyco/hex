// Internal declarations shared between meeting_capsule_mac.m and meeting_capsule_input_mac.m.
#pragma once

#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#include <math.h>
#include <stdint.h>
#include "meeting_capsule_anim.h"
#include "meeting_capsule_motion.h"

void hex_mc_push_action(uint32_t tag);

static inline NSPoint cap_corner_origin(uint64_t corner, NSSize size, NSRect vf) {
    BOOL right = (corner == 1 || corner == 3);
    BOOL bottom = (corner >= 2);
    CGFloat x = right ? (NSMaxX(vf) - MB_SCREEN_INSET - size.width) : (NSMinX(vf) + MB_SCREEN_INSET);
    CGFloat y = bottom ? (NSMinY(vf) + MB_SCREEN_INSET) : (NSMaxY(vf) - MB_SCREEN_INSET - size.height);
    return NSMakePoint(round(x), round(y));
}

static inline NSScreen *cap_screen_at(NSPoint mid) {
    NSArray<NSScreen *> *screens = [NSScreen screens];
    for (NSScreen *s in screens) {
        if (NSPointInRect(mid, s.frame)) return s;
    }
    NSScreen *best = nil;
    CGFloat bestD = CGFLOAT_MAX;
    for (NSScreen *s in screens) {
        NSRect f = s.frame;
        CGFloat cx = fmax(NSMinX(f), fmin(NSMaxX(f), mid.x));
        CGFloat cy = fmax(NSMinY(f), fmin(NSMaxY(f), mid.y));
        CGFloat d = (mid.x - cx) * (mid.x - cx) + (mid.y - cy) * (mid.y - cy);
        if (d < bestD) {
            bestD = d;
            best = s;
        }
    }
    return best ?: ([NSScreen mainScreen] ?: screens.firstObject);
}

@interface HexCapsulePanel : NSPanel
@end

@interface HexCapLinkProxy : NSObject
@property (nonatomic, weak) id target;
@property (nonatomic, assign) SEL action;
- (void)tick:(id)sender;
@end

typedef struct {
    CGRect rect;
    uint32_t tag;
} CapHit;

@protocol HexCapsuleSurfaceDelegate <NSObject>
- (void)capsuleSurfaceHoverChanged:(BOOL)inside;
- (void)capsuleSurfaceControlTouched;
- (void)capsuleSurfaceDragBeganAt:(CFTimeInterval)now;
- (void)capsuleSurfaceDraggedTo:(NSPoint)winOrigin at:(CFTimeInterval)now;
- (void)capsuleSurfaceDragEndedAt:(CFTimeInterval)now;
- (void)capsuleSurfaceClickedBackground;
- (void)capsuleSurfaceAction:(uint32_t)tag;
@end

@class HexMeetShell;

@interface HexCapsuleSurfaceView : NSView {
@public
    MbStage stage;
    HgTrack q[MB_GROUPS];
    double wait[MB_GROUPS];
    HgTrack pz, mz, cp, ct;
    HgTrack hov[kCapTagCount];
    HgTrack prs[kCapTagCount];
    HgMeter you, call;
    HexRimMotion rim;
    double act, clock;
    int rimStatus;
    BOOL meterActive;
    HexMeetShell *shell;
    CapHit hits[16];
    int hitCount;
    CGAffineTransform hitToPill;
    BOOL recordHits;
}
@property (nonatomic, weak) id<HexCapsuleSurfaceDelegate> delegate;
@property (nonatomic, assign) uint64_t kind, corner, flags, elapsedSec, countdownSec;
@property (nonatomic, assign) BOOL expanded, snapshotMode, pointerInside, pointerInTarget;
@property (nonatomic, assign) double countdownRem, stayLeft;
@property (nonatomic, assign) NSSize targetSize;
@property (nonatomic, copy) NSString *titleText, *subtitleText, *urlText;
@property (nonatomic, assign, readonly) BOOL dragging;
@property (nonatomic, assign) uint32_t hoveredTag, pressedTag;
- (void)installGlass:(BOOL)liquidOK;
- (int)activeMode;
- (void)aimControls;
- (void)snapAll;
- (BOOL)stepBy:(double)dt reduced:(BOOL)reduced;
- (void)syncShell;
- (void)markInkDirty;
- (NSRect)currentPillRect;
- (NSRect)currentShellRect;
- (NSRect)targetPillRect;
- (CGRect)hitRectForTag:(uint32_t)tag;
- (uint32_t)hitTagAt:(NSPoint)pt;
- (void)handlePointerAt:(NSPoint)pt;
- (void)handlePointerOutside;
- (void)cancelDrag;
@end

@interface HexMeetingCapsule : NSObject {
@package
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
- (double)currentStayLeftAt:(CFTimeInterval)now;
- (NSPoint)currentPillScreenOrigin;
- (void)syncDisplayLink;
- (void)syncPanelFrameAllowShrink:(BOOL)allowShrink forceScreen:(NSScreen *)forcedScreen;
- (void)pushSurfaceStateAt:(CFTimeInterval)now;
@end

@interface HexMeetingCapsule (Interaction) <HexCapsuleSurfaceDelegate>
- (void)installPointerMonitors;
- (void)removePointerMonitors;
- (void)syncPointer;
- (void)setRecordingExpanded:(BOOL)exp;
- (void)setOfferMoreOpen:(BOOL)open;
@end
