#pragma once

#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <math.h>
#include <stdint.h>
#include <unistd.h>

// Thread-safe self-window filter for screenshots, picker, and screen recording (#4784).
// Uses CGWindowListCopyWindowInfo instead of NSApp.windows so background callers
// (frozen-frame capture, screen_rec control queue, capture workers) never dispatch_sync
// onto a potentially blocked main thread. All Blood Hex overlays and panels sit above
// layer 0 (NSFloatingWindowLevel, NSStatusWindowLevel, or capture overlay level) and/or
// set NSWindowSharingNone; only normal windows (HexShotEditorWindow, HexRecEditorWindow,
// and the companion/Settings window) are layer 0 with sharing enabled.

static inline BOOL ssf_is_capturable_self_cg(NSDictionary *info, pid_t selfPid) {
    if (![info isKindOfClass:[NSDictionary class]]) return NO;
    NSNumber *pid = info[(__bridge NSString *)kCGWindowOwnerPID];
    NSNumber *layer = info[(__bridge NSString *)kCGWindowLayer];
    NSNumber *sharing = info[(__bridge NSString *)kCGWindowSharingState];
    NSNumber *alpha = info[(__bridge NSString *)kCGWindowAlpha];
    if (![pid isKindOfClass:[NSNumber class]] || pid.intValue != selfPid) return NO;
    if (![layer isKindOfClass:[NSNumber class]] || layer.intValue != 0) return NO;
    if (![sharing isKindOfClass:[NSNumber class]] || sharing.intValue == (int)kCGWindowSharingNone) return NO;
    if ([alpha isKindOfClass:[NSNumber class]] && !(alpha.doubleValue > 0.0)) return NO;
    NSDictionary *bd = info[(__bridge NSString *)kCGWindowBounds];
    CGRect r = CGRectZero;
    if (![bd isKindOfClass:[NSDictionary class]] ||
        !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)bd, &r)) return NO;
    if (!isfinite(r.size.width) || !isfinite(r.size.height)) return NO;
    return r.size.width >= 40.0 && r.size.height >= 40.0;
}

static inline NSSet<NSNumber *> *ssf_capturable_self_window_ids(void) {
    CFArrayRef raw = CGWindowListCopyWindowInfo(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID);
    if (!raw) return [NSSet set];
    NSArray *windows = CFBridgingRelease(raw);
    pid_t selfPid = getpid();
    NSMutableSet<NSNumber *> *out = [NSMutableSet set];
    for (NSDictionary *info in windows) {
        if (!ssf_is_capturable_self_cg(info, selfPid)) continue;
        NSNumber *wid = info[(__bridge NSString *)kCGWindowNumber];
        if ([wid isKindOfClass:[NSNumber class]]) {
            uint32_t n = (uint32_t)wid.unsignedIntValue;
            if (n != 0) [out addObject:@(n)];
        }
    }
    return out;
}

static inline BOOL ssf_is_capturable_self_window(uint32_t wid, NSSet<NSNumber *> *allowed) {
    return wid != 0 && allowed != nil && [allowed containsObject:@(wid)];
}

static inline NSArray<SCWindow *> *ssf_self_except_sc_windows(
    NSArray<SCWindow *> *all, pid_t selfPid, NSSet<NSNumber *> *allowed) {
    if (all.count == 0 || allowed.count == 0) return @[];
    NSMutableArray<SCWindow *> *out = [NSMutableArray array];
    for (SCWindow *win in all) {
        SCRunningApplication *owner = win.owningApplication;
        if (owner && owner.processID == selfPid &&
            ssf_is_capturable_self_window((uint32_t)win.windowID, allowed)) {
            [out addObject:win];
        }
    }
    return out;
}
