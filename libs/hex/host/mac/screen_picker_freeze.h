// Pre-input frozen display snapshot helper for screen_picker_mac.m (Hex #4076 / #4082).
// Extracted from screen_picker_mac.m to keep the main file well under the 800-line budget.
#ifndef HEX_SCREEN_PICKER_FREEZE_H
#define HEX_SCREEN_PICKER_FREEZE_H

#import "screen_capture_frame.h"
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <dispatch/dispatch.h>
#include <stdint.h>
#include <unistd.h>

@interface HexFrozenImage : NSObject { @public CGImageRef image; CGRect boundsCG; }
@end
@implementation HexFrozenImage
- (void)dealloc { if (image) CGImageRelease(image); }
@end

@interface HexPickerFreezeState : NSObject {
@public
    BOOL abandoned;
    SCShareableContent *content;
    NSMutableDictionary<NSNumber *, HexFrozenImage *> *images;
}
@end
@implementation HexPickerFreezeState
@end

static inline void picker_display_px(SCDisplay *d, size_t *ow, size_t *oh) {
    CGDisplayModeRef dm = CGDisplayCopyDisplayMode(d.displayID);
    size_t pw = dm ? CGDisplayModeGetPixelWidth(dm) : 0u;
    size_t ph = dm ? CGDisplayModeGetPixelHeight(dm) : 0u;
    if (dm) CGDisplayModeRelease(dm);
    if (pw == 0u) pw = (size_t)MAX(1L, d.width);
    if (ph == 0u) ph = (size_t)MAX(1L, d.height);
    *ow = pw <= 100000u ? pw : 100000u;
    *oh = ph <= 100000u ? ph : 100000u;
}

static inline BOOL picker_freeze_abandoned(HexPickerFreezeState *st, uint64_t seq, BOOL (*is_current)(uint64_t)) {
    BOOL gone = NO;
    @synchronized(st) { gone = st->abandoned; }
    return gone || !is_current(seq);
}

static inline void picker_capture_display_legacy(SCContentFilter *filter, size_t w, size_t h, void (^done)(CGImageRef)) {
    SCStreamConfiguration *cfg = [SCStreamConfiguration new];
    cfg.width = w;
    cfg.height = h;
    cfg.showsCursor = NO;
    cfg.scalesToFit = YES;
    [SCScreenshotManager captureImageWithFilter:filter configuration:cfg completionHandler:^(CGImageRef img, NSError *err) {
        (void)err;
        done(img);
    }];
}

static inline NSDictionary<NSNumber *, HexFrozenImage *> *hex_picker_capture_frozen_displays(
    uint64_t seq, BOOL hide_desktop_icons, BOOL (*is_current)(uint64_t)
) {
    if (!CGPreflightScreenCaptureAccess() || !is_current(seq)) return nil;
    dispatch_time_t deadline = dispatch_time(DISPATCH_TIME_NOW, (int64_t)(2ull * NSEC_PER_SEC));
    HexPickerFreezeState *st = [HexPickerFreezeState new];
    st->images = [NSMutableDictionary dictionary];
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    // Include desktop windows when hiding desktop icons so Finder's desktop-icon layer can be excluded.
    [SCShareableContent getShareableContentExcludingDesktopWindows:!hide_desktop_icons
                                               onScreenWindowsOnly:YES
                                                 completionHandler:^(SCShareableContent *sc, NSError *err) {
        (void)err;
        @synchronized(st) { if (!st->abandoned && sc) st->content = sc; }
        dispatch_semaphore_signal(sem);
    }];
    if (dispatch_semaphore_wait(sem, deadline) != 0) {
        @synchronized(st) {
            st->abandoned = YES;
            st->content = nil;
        }
        return nil;
    }
    SCShareableContent *content = nil;
    @synchronized(st) {
        content = st->content;
        st->content = nil;
    }
    if (!content || content.displays.count == 0 || !is_current(seq)) return nil;
    pid_t self_pid = getpid();
    NSSet<NSNumber *> *allowed_self = ssf_capturable_self_window_ids();
    dispatch_group_t group = dispatch_group_create();
    for (SCDisplay *display in content.displays) {
        SCContentFilter *filter = hex_sc_display_filter_with_self(content, display, self_pid, hide_desktop_icons, allowed_self);
        if (!filter) continue;
        CGDirectDisplayID did = display.displayID;
        CGRect dbounds = display.frame;
        if (CGRectIsEmpty(dbounds)) dbounds = CGDisplayBounds(did);
        size_t w = 1, h = 1;
        picker_display_px(display, &w, &h);
        dispatch_group_enter(group);
        void (^finish)(CGImageRef) = ^(CGImageRef img) {
            @synchronized(st) {
                if (!st->abandoned && img) {
                    HexFrozenImage *fi = [HexFrozenImage new];
                    fi->image = CGImageRetain(img);
                    fi->boundsCG = dbounds;
                    st->images[@((uint64_t)did)] = fi;
                }
            }
            dispatch_group_leave(group);
        };
        BOOL started_modern = NO;
#if defined(__MAC_26_0) && __MAC_OS_X_VERSION_MAX_ALLOWED >= __MAC_26_0
        if (@available(macOS 26.0, *)) {
            Class cfg_cls = NSClassFromString(@"SCScreenshotConfiguration");
            SEL cap_sel = @selector(captureScreenshotWithFilter:configuration:completionHandler:);
            SCScreenshotConfiguration *scfg = (cfg_cls && [SCScreenshotManager respondsToSelector:cap_sel]) ? [cfg_cls new] : nil;
            if (scfg) {
                scfg.width = (NSInteger)w;
                scfg.height = (NSInteger)h;
                scfg.showsCursor = NO;
                scfg.ignoreShadows = NO;
                scfg.ignoreClipping = NO;
                scfg.includeChildWindows = YES;
                scfg.dynamicRange = SCScreenshotDynamicRangeSDR;
                started_modern = YES;
                [SCScreenshotManager captureScreenshotWithFilter:filter configuration:scfg completionHandler:^(SCScreenshotOutput *out, NSError *err) {
                    if (!err && out && out.sdrImage) finish(out.sdrImage);
                    else if (picker_freeze_abandoned(st, seq, is_current)) dispatch_group_leave(group);
                    else picker_capture_display_legacy(filter, w, h, finish);
                }];
            }
        }
#endif
        if (!started_modern) picker_capture_display_legacy(filter, w, h, finish);
    }
    (void)dispatch_group_wait(group, deadline);
    NSDictionary<NSNumber *, HexFrozenImage *> *result = nil;
    @synchronized(st) {
        if (is_current(seq) && st->images.count > 0) result = [st->images copy];
        st->abandoned = YES;
        [st->images removeAllObjects];
    }
    return result;
}

#endif // HEX_SCREEN_PICKER_FREEZE_H
