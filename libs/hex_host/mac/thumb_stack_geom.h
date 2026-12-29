// Pure geometry, drag/swipe thresholds, stack-order slot mapping, and dismiss tooltip helpers
// for the macOS Quick Access thumbnail stack (thumb_stack_mac.m).
// Mirrors Rust Hex PRs #4289, #4313, and #4328 (Quick Access parts).
#ifndef HEX_THUMB_STACK_GEOM_H
#define HEX_THUMB_STACK_GEOM_H

#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
#include <math.h>
#include <stdint.h>

// Card, stack, and control metrics (points).
static const CGFloat kCardW = 204.0;
static const CGFloat kCardH = 144.0;
static const CGFloat kCardR = 16.0;
static const CGFloat kInset = 24.0;
static const CGFloat kGap = 12.0;
static const CGFloat kCoverScale = 1.3;
static const CGFloat kCoverBlur = 14.0;
static const CGFloat kActionBlur = 2.4;
static const CGFloat kTarget = 44.0;
static const CGFloat kCorner = 2.0;
static const CGFloat kCornerFace = 28.0;
static const CGFloat kEditFace = 32.0;
static const CGFloat kCopyW = 92.0;
static const CGFloat kCopyH = 32.0;
static const CGFloat kPairGap = 8.0;
static const CGFloat kCornerInset = 10.0; // kCorner + (kTarget - kCornerFace) * 0.5
static const CGFloat kBadgeH = 18.0;
static const CGFloat kBadgePadX = 6.0;
static const CGFloat kBadgeGap = 4.0;
static const CGFloat kBadgeDot = 2.0;
static const CGFloat kBadgeSpeaker = 12.0;
static const CGFloat kBadgeMaxW = 120.0;
static const CGFloat kDragThreshold = 4.0;
static const NSTimeInterval kAutoCloseSec = 30.0;
static const NSTimeInterval kCopiedNoteSec = 1.6;
static const NSTimeInterval kDismissHintSec = 2.0;
static const NSUInteger kMaxCardsCap = 6;
static const uint64_t kThumbKindFlagTempLease = 1ull << 8;

// Thumb-stack action codes returned by hex_mac_thumb_poll.
enum {
    kThumbActOpen = 1,
    kThumbActCopy = 2,
    kThumbActPin = 3,
    kThumbActTrash = 4,
    kThumbActReveal = 5,
    kThumbActPlay = 6,
    kThumbActDismiss = 7,
};

// Stack order codes passed to hex_mac_thumb_set_stack_order.
enum {
    kThumbOrderNewestFirst = 0,
    kThumbOrderOldestFirst = 1,
};

// Two-finger trackpad swipe-to-dismiss constants (Rust Hex #4328 swipe.rs).
static const CGFloat kSwipeLockThreshold = 3.0;
static const CGFloat kSwipeAxisRatio = 1.25;
static const CGFloat kSwipeDismissFraction = 0.35;
static const CGFloat kSwipeFlickMinDist = 12.0;
static const CGFloat kSwipeFlickMinVel = 420.0;
static const CGFloat kSwipeRubberRange = 48.0;
static const CGFloat kSwipeRubberMax = 32.0;
static const CGFloat kSwipeRubberMaxTravel = 96.0; // 48 * 32 / (48 - 32)
static const double kSwipeMinVelDt = 0.002;
static const double kSwipeMaxVelDt = 0.15;
static const CGFloat kSwipeVelAlpha = 0.45;
static const CGFloat kSwipeHideActionsEps = 0.5;
static const CGFloat kSwipeFadeSpan = 1.4;
static const CGFloat kSwipeFadeMax = 0.45;

typedef struct {
    CGRect dismissHit;
    CGRect topRightHit;
    CGRect copyHit;
    CGRect copyFace;
    CGRect editHit;
    CGPoint editCenter;
    CGRect trashHit;
    CGRect trailingHit;
} ThumbCardLayout;

static inline BOOL thumbDragPastThreshold(CGFloat dx, CGFloat dy) {
    if (!isfinite(dx) || !isfinite(dy)) return NO;
    return (dx * dx + dy * dy) >= (kDragThreshold * kDragThreshold);
}

static inline ThumbCardLayout thumbCardLayout(CGFloat w, CGFloat h) {
    CGFloat right = w - kCorner - kTarget;
    CGFloat bottom = h - kCorner - kTarget;
    CGFloat pairW = kCopyW + kPairGap + kEditFace;
    CGFloat copyX = (w - pairW) * 0.5;
    CGFloat editX = copyX + kCopyW + kPairGap - (kTarget - kEditFace) * 0.5;
    CGFloat centerY = (h - kTarget) * 0.5;
    ThumbCardLayout lay;
    lay.dismissHit = CGRectMake(kCorner, kCorner, kTarget, kTarget);
    lay.topRightHit = CGRectMake(right, kCorner, kTarget, kTarget);
    lay.copyHit = CGRectMake(copyX, centerY, kCopyW, kTarget);
    lay.copyFace = CGRectMake(copyX, (h - kCopyH) * 0.5, kCopyW, kCopyH);
    lay.editHit = CGRectMake(editX, centerY, kTarget, kTarget);
    lay.editCenter = CGPointMake(editX + kTarget * 0.5, centerY + kTarget * 0.5);
    lay.trashHit = CGRectMake(kCorner, bottom, kTarget, kTarget);
    lay.trailingHit = CGRectMake(right, bottom, kTarget, kTarget);
    return lay;
}

static inline CGRect thumbBadgeRect(CGFloat cardW, CGFloat cardH, CGFloat contentW) {
    CGFloat avail = fmin(kBadgeMaxW, fmax(0.0, cardW - 2.0 * kCornerInset));
    CGFloat pw = fmin(avail, fmax(0.0, contentW));
    CGFloat x = round((cardW - pw) * 0.5);
    CGFloat y = fmax(0.0, cardH - kCornerInset - kBadgeH);
    return CGRectMake(x, y, pw, kBadgeH);
}

// `cardIndex` is 0 for the newest card and `count - 1` for the oldest.
// Slot 0 is always the slot nearest the chosen screen corner.
static inline NSUInteger thumbSlotIndex(NSUInteger cardIndex, NSUInteger count, uint64_t order) {
    if (order == kThumbOrderOldestFirst && count > 0 && cardIndex < count) {
        return count - 1u - cardIndex;
    }
    return cardIndex;
}

// Preserves Blood Hex CapsuleCorner.code(): 0=TopLeft, 1=TopRight, 2=BottomLeft, 3=BottomRight.
static inline NSRect thumbFrameForSlot(NSRect vf, uint64_t corner, NSUInteger slot) {
    BOOL left = (corner == 0 || corner == 2);
    BOOL top = (corner == 0 || corner == 1);
    CGFloat x = left ? NSMinX(vf) + kInset : NSMaxX(vf) - kInset - kCardW;
    CGFloat y = top
        ? NSMaxY(vf) - kInset - kCardH - (CGFloat)slot * (kCardH + kGap)
        : NSMinY(vf) + kInset + (CGFloat)slot * (kCardH + kGap);
    return NSMakeRect(round(x), round(y), kCardW, kCardH);
}

static inline NSUInteger thumbMaxFitForHeight(CGFloat visibleHeight) {
    CGFloat room = visibleHeight - 2.0 * kInset;
    NSUInteger maxFit = room >= kCardH ? (NSUInteger)floor((room + kGap) / (kCardH + kGap)) : 1;
    if (maxFit > kMaxCardsCap) maxFit = kMaxCardsCap;
    if (maxFit < 1) maxFit = 1;
    return maxFit;
}

static inline NSRect thumbHintFrame(NSRect vf, uint64_t corner, CGFloat w, CGFloat h) {
    BOOL left = (corner == 0 || corner == 2);
    BOOL top = (corner == 0 || corner == 1);
    CGFloat x = left ? NSMinX(vf) + kInset : NSMaxX(vf) - kInset - w;
    CGFloat y = top ? NSMaxY(vf) - kInset - h : NSMinY(vf) + kInset;
    return NSMakeRect(round(x), round(y), round(w), round(h));
}

static inline CGFloat thumbSwipeSign(uint64_t corner) {
    return (corner == 0 || corner == 2) ? -1.0 : 1.0;
}

static inline CGFloat thumbSwipeMapSigned(CGFloat travel) {
    if (travel >= 0.0) return travel;
    CGFloat d = -travel;
    return -fmin(d / (1.0 + d / kSwipeRubberRange), kSwipeRubberMax);
}

static inline CGFloat thumbSwipeOpacity(CGFloat offset, CGFloat sign, CGFloat width) {
    CGFloat outward = offset * sign;
    if (outward <= 0.0) return 1.0;
    CGFloat frac = outward / (fmax(1.0, width) * kSwipeFadeSpan);
    if (frac > kSwipeFadeMax) frac = kSwipeFadeMax;
    return 1.0 - frac;
}

static inline BOOL thumbSwipeShouldDismiss(CGFloat outward, CGFloat velocity, CGFloat width, BOOL cancelled) {
    if (cancelled) return NO;
    CGFloat w = fmax(1.0, width);
    if (outward >= w * kSwipeDismissFraction) return YES;
    return outward >= kSwipeFlickMinDist && velocity >= kSwipeFlickMinVel;
}

typedef NS_ENUM(NSInteger, ThumbSwipePhase) {
    ThumbSwipePhaseBegan = 0,
    ThumbSwipePhaseChanged = 1,
    ThumbSwipePhaseEnded = 2,
    ThumbSwipePhaseCancelled = 3,
};

typedef NS_ENUM(NSInteger, ThumbSwipeResult) {
    ThumbSwipeIgnored = 0,
    ThumbSwipeProbing = 1,
    ThumbSwipeMoved = 2,
    ThumbSwipeDismiss = 3,
    ThumbSwipeSnapBack = 4,
    ThumbSwipeSwallowed = 5,
};

typedef struct {
    BOOL probing;
    BOOL probeRejected;
    CGFloat probeDx;
    CGFloat probeDy;
    double probeStart;
    BOOL active;
    CGFloat travel;
    CGFloat offset;
    CGFloat velocity;
    BOOL hasVelocity;
    double lastTime;
    BOOL swallowMomentum;
} ThumbSwipeState;

static inline void thumbSwipeClearTrack(ThumbSwipeState *st) {
    st->probing = NO;
    st->probeRejected = NO;
    st->probeDx = 0.0;
    st->probeDy = 0.0;
    st->probeStart = 0.0;
    st->active = NO;
    st->travel = 0.0;
    st->offset = 0.0;
    st->velocity = 0.0;
    st->hasVelocity = NO;
    st->lastTime = 0.0;
}

static inline void thumbSwipeUpdateVelocity(ThumbSwipeState *st, CGFloat signedDx, double now) {
    if (signedDx == 0.0) return;
    double dt = now - st->lastTime;
    if (dt > kSwipeMaxVelDt) {
        st->velocity = 0.0;
        st->hasVelocity = NO;
    } else if (dt >= kSwipeMinVelDt) {
        CGFloat sample = signedDx / (CGFloat)dt;
        if (st->hasVelocity) {
            st->velocity = st->velocity * (1.0 - kSwipeVelAlpha) + sample * kSwipeVelAlpha;
        } else {
            st->hasVelocity = YES;
            st->velocity = sample;
        }
    }
    if (dt >= 0.0) st->lastTime = now;
}

static inline ThumbSwipeResult thumbSwipeFeed(
    ThumbSwipeState *st,
    CGFloat dx,
    CGFloat dy,
    CGFloat sign,
    double now,
    ThumbSwipePhase phase,
    BOOL isMomentum,
    CGFloat width
) {
    if (!isfinite(dx) || !isfinite(dy)) return ThumbSwipeIgnored;
    if (isMomentum) {
        if (!st->swallowMomentum) return ThumbSwipeIgnored;
        if (phase == ThumbSwipePhaseEnded || phase == ThumbSwipePhaseCancelled) {
            st->swallowMomentum = NO;
        }
        return ThumbSwipeSwallowed;
    }
    st->swallowMomentum = NO;
    if (st->active && phase != ThumbSwipePhaseBegan) {
        if (dx != 0.0 && phase != ThumbSwipePhaseCancelled) {
            CGFloat signedDx = dx * sign;
            st->travel = fmax(st->travel + signedDx, -kSwipeRubberMaxTravel);
            st->offset = thumbSwipeMapSigned(st->travel) * sign;
            thumbSwipeUpdateVelocity(st, signedDx, now);
        }
        if (phase == ThumbSwipePhaseEnded || phase == ThumbSwipePhaseCancelled) {
            BOOL cancelled = (phase == ThumbSwipePhaseCancelled);
            CGFloat outward = st->offset * sign;
            BOOL stale = (now - st->lastTime) > kSwipeMaxVelDt;
            CGFloat vel = (cancelled || stale) ? 0.0 : st->velocity;
            BOOL dismiss = thumbSwipeShouldDismiss(outward, vel, width, cancelled);
            thumbSwipeClearTrack(st);
            st->swallowMomentum = !cancelled;
            return dismiss ? ThumbSwipeDismiss : ThumbSwipeSnapBack;
        }
        return dx != 0.0 ? ThumbSwipeMoved : ThumbSwipeProbing;
    }
    if (st->active) thumbSwipeClearTrack(st);
    if (phase == ThumbSwipePhaseEnded || phase == ThumbSwipePhaseCancelled) {
        thumbSwipeClearTrack(st);
        return ThumbSwipeIgnored;
    }
    if (phase == ThumbSwipePhaseBegan || !st->probing) {
        st->probing = YES;
        st->probeRejected = NO;
        st->probeDx = 0.0;
        st->probeDy = 0.0;
        st->probeStart = now;
    }
    if (dx == 0.0 && dy == 0.0) return ThumbSwipeIgnored;
    if (st->probeRejected) return ThumbSwipeIgnored;
    st->probeDx += dx;
    st->probeDy += dy;
    CGFloat ax = fabs(st->probeDx);
    CGFloat ay = fabs(st->probeDy);
    if (ay >= kSwipeLockThreshold && ay >= ax * kSwipeAxisRatio) {
        st->probeRejected = YES;
        return ThumbSwipeIgnored;
    }
    if (ax >= kSwipeLockThreshold && ax > ay * kSwipeAxisRatio) {
        CGFloat totalDx = st->probeDx;
        double start = st->probeStart;
        thumbSwipeClearTrack(st);
        st->active = YES;
        st->lastTime = start;
        CGFloat signedDx = totalDx * sign;
        st->travel = fmax(signedDx, -kSwipeRubberMaxTravel);
        st->offset = thumbSwipeMapSigned(st->travel) * sign;
        thumbSwipeUpdateVelocity(st, signedDx, now);
        return ThumbSwipeMoved;
    }
    return ax >= ay ? ThumbSwipeProbing : ThumbSwipeIgnored;
}

static inline BOOL thumbPathHasDirPrefix(NSString *path, NSString *dir) {
    if (dir.length == 0) return NO;
    NSString *clean = dir;
    while (clean.length > 1 && [clean hasSuffix:@"/"]) {
        clean = [clean substringToIndex:clean.length - 1];
    }
    if ([path isEqualToString:clean]) return YES;
    return [path hasPrefix:[clean stringByAppendingString:@"/"]];
}

static inline BOOL thumbIsTempPath(NSString *path, NSString *tmpDir) {
    if (path.length == 0) return YES;
    NSString *parent = [path stringByDeletingLastPathComponent];
    if (parent.length == 0) return YES;
    if ([parent.lastPathComponent isEqualToString:@"tmp-recordings"] ||
        [parent.lastPathComponent isEqualToString:@"tmp-stills"]) return YES;
    if (thumbPathHasDirPrefix(parent, @"/tmp") ||
        thumbPathHasDirPrefix(parent, @"/private/tmp") ||
        thumbPathHasDirPrefix(parent, @"/var/folders") ||
        thumbPathHasDirPrefix(parent, @"/private/var/folders")) {
        return YES;
    }
    if (tmpDir.length > 0 && thumbPathHasDirPrefix(parent, tmpDir)) return YES;
    return NO;
}

static inline NSString *thumbFolderDisplayName(NSString *path) {
    if (path.length == 0) return @"Captures";
    NSString *parent = [path stringByDeletingLastPathComponent];
    NSString *leaf = parent.lastPathComponent;
    if (leaf.length == 0 || [leaf isEqualToString:@"/"]) return @"Captures";
    if ([leaf isEqualToString:@"screenshots"]) return @"Screenshots";
    if ([leaf isEqualToString:@"screen-recordings"]) return @"Screen Recordings";
    if ([leaf isEqualToString:@"annotations"]) return @"Annotations";
    return leaf;
}

static inline NSString *thumbDismissTooltip(NSString *path, NSString *tmpDir) {
    if (thumbIsTempPath(path, tmpDir)) return @"Dismiss · Not saved";
    return [NSString stringWithFormat:@"Dismiss · Kept in %@", thumbFolderDisplayName(path)];
}

#endif
