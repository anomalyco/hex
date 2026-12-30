// Window screenshot framing (Hex #4051) and non-destructive Finder desktop-icon
// exclusion for ScreenCaptureKit display stills (Hex #4082).
//
// Wallpaper is read strictly from AppKit's desktopImageURLForScreen: image file;
// it never captures the desktop as a fallback. Desktop-icon hiding excludes only
// Finder's kCGDesktopIconWindowLevel windows via SCContentFilter and never
// modifies com.apple.finder defaults or restarts Finder.
#ifndef HEX_SCREEN_CAPTURE_FRAME_H
#define HEX_SCREEN_CAPTURE_FRAME_H

#include <math.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

#define HEX_WF_MAX_PADDING_PT 128ull
#define HEX_WF_MAX_DENSITY 4.0
#define HEX_WF_SHADOW_SIGMA_PT 10.0
#define HEX_WF_SHADOW_OFFSET_PT 6.0
#define HEX_WF_SHADOW_OPACITY 0.34
#define HEX_WF_MAX_PIXELS (48ull * 1024ull * 1024ull)
#define HEX_WF_MAX_WALLPAPER_BYTES (64ull * 1024ull * 1024ull)
#define HEX_SC_FINDER_BUNDLE_ID "com.apple.finder"

typedef struct {
    size_t width;
    size_t height;
    size_t content;          // inset from each output edge to the window, in pixels
    int shadow;
    size_t shadow_offset_px; // downward shift in pixels
    double shadow_blur_px;   // CoreGraphics shadow blur radius in pixels
} HexWindowFrameLayout;

static inline double hex_wf_density(double scale) {
    if (isfinite(scale) && scale > 0.0) {
        return scale < HEX_WF_MAX_DENSITY ? scale : HEX_WF_MAX_DENSITY;
    }
    return 1.0;
}

static inline int hex_wf_compute_layout(
    size_t img_w, size_t img_h, double scale,
    uint64_t padding_pt, int shadow,
    HexWindowFrameLayout *out
) {
    if (!out || img_w == 0 || img_h == 0) return 0;
    double density = hex_wf_density(scale);
    uint64_t clamped_pt = padding_pt > HEX_WF_MAX_PADDING_PT ? HEX_WF_MAX_PADDING_PT : padding_pt;
    size_t pad_px = (size_t)llround((double)clamped_pt * density);
    size_t shadow_extra = 0;
    size_t shadow_offset = 0;
    double shadow_blur = 0.0;
    if (shadow) {
        double sigma = HEX_WF_SHADOW_SIGMA_PT * density;
        shadow_offset = (size_t)llround(HEX_WF_SHADOW_OFFSET_PT * density);
        // Reserve 3 sigma plus downward offset and 1 px so the shadow never clips.
        shadow_extra = (size_t)ceil(3.0 * sigma) + shadow_offset + 1u;
        shadow_blur = fmax(1.0, 2.0 * sigma);
    }
    size_t content = pad_px > shadow_extra ? pad_px : shadow_extra;
    if (content > SIZE_MAX / 2u) return 0;
    size_t sides = content * 2u;
    if (img_w > SIZE_MAX - sides || img_h > SIZE_MAX - sides) return 0;
    size_t width = img_w + sides;
    size_t height = img_h + sides;
    if ((uint64_t)width > HEX_WF_MAX_PIXELS / (uint64_t)height) return 0;
    out->width = width;
    out->height = height;
    out->content = content;
    out->shadow = shadow ? 1 : 0;
    out->shadow_offset_px = shadow_offset;
    out->shadow_blur_px = shadow_blur;
    return 1;
}

typedef struct {
    uint32_t window_id;
    int32_t owner_pid;
    int32_t layer;
    const char *owner_bundle; // nullable
} HexScWindowFact;

static inline int hex_sc_is_finder_bundle(const char *bundle_id) {
    return bundle_id != NULL && strcmp(bundle_id, HEX_SC_FINDER_BUNDLE_ID) == 0;
}

static inline int hex_sc_is_finder_desktop_icon_window(const char *bundle_id, int32_t layer, int32_t desktop_icon_level) {
    return hex_sc_is_finder_bundle(bundle_id) && layer == desktop_icon_level;
}

// Plans window IDs to exclude when `hide_desktop_icons` is enabled: all windows owned by
// `self_pid` plus Finder's desktop-icon layer windows. Ordinary Finder windows, panels,
// menus, the Dock, and the wallpaper stay visible. Fails closed (returns 0) when Finder
// or its desktop-icon window cannot be identified in the snapshot (Hex #4082).
static inline int hex_sc_plan_desktop_icon_exclusions(
    int has_finder_app,
    const HexScWindowFact *windows, size_t count,
    int32_t self_pid, int32_t desktop_icon_level,
    uint32_t *out_ids, size_t out_cap, size_t *out_count
) {
    if (out_count) *out_count = 0;
    if (!windows && count > 0) return 0;
    int has_finder = has_finder_app != 0;
    int found_icons = 0;
    size_t n = 0;
    for (size_t i = 0; i < count; i++) {
        const HexScWindowFact *w = &windows[i];
        if (hex_sc_is_finder_bundle(w->owner_bundle)) has_finder = 1;
        int is_icon = hex_sc_is_finder_desktop_icon_window(w->owner_bundle, w->layer, desktop_icon_level);
        int is_self = (self_pid > 0 && w->owner_pid == self_pid);
        if (is_icon) found_icons = 1;
        if (is_icon || is_self) {
            if (out_ids && n < out_cap) out_ids[n] = w->window_id;
            n++;
        }
    }
    if (!has_finder || !found_icons) return 0;
    if (out_ids && n > out_cap) return 0;
    if (out_count) *out_count = n;
    return 1;
}

#ifdef __OBJC__
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ImageIO/ImageIO.h>
#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>

// Aspect-fill (cover) rect centered over a (dst_w x dst_h) canvas.
static inline CGRect hex_wf_cover_rect(size_t src_w, size_t src_h, size_t dst_w, size_t dst_h) {
    if (src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0) return CGRectZero;
    double sx = (double)dst_w / (double)src_w;
    double sy = (double)dst_h / (double)src_h;
    double s = sx > sy ? sx : sy;
    double dw = (double)src_w * s;
    double dh = (double)src_h * s;
    return CGRectMake((CGFloat)(((double)dst_w - dw) * 0.5),
                      (CGFloat)(((double)dst_h - dh) * 0.5),
                      (CGFloat)dw, (CGFloat)dh);
}

// Pure CoreGraphics compositor: draws optional `wallpaper_img` (cover-fitted),
// optional soft drop shadow following `window_img`'s alpha silhouette, and
// `window_img` centered with `layout->content` pixel inset. Returns +1 or NULL.
static inline CGImageRef hex_wf_compose_image(
    CGImageRef window_img, CGImageRef wallpaper_img, const HexWindowFrameLayout *layout
) CF_RETURNS_RETAINED {
    if (!window_img || !layout || layout->width == 0 || layout->height == 0) return NULL;
    size_t img_w = CGImageGetWidth(window_img);
    size_t img_h = CGImageGetHeight(window_img);
    if (img_w == 0 || img_h == 0) return NULL;
    if (layout->content > layout->width / 2u || layout->content > layout->height / 2u) return NULL;
    if (img_w + layout->content * 2u != layout->width || img_h + layout->content * 2u != layout->height) return NULL;
    if ((uint64_t)layout->width > HEX_WF_MAX_PIXELS / (uint64_t)layout->height) return NULL;

    CGColorSpaceRef cs = CGImageGetColorSpace(window_img);
    BOOL owned_cs = NO;
    if (!cs || CGColorSpaceGetModel(cs) != kCGColorSpaceModelRGB || !CGColorSpaceSupportsOutput(cs)) {
        cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        owned_cs = YES;
    }
    if (!cs) return NULL;

    CGContextRef ctx = CGBitmapContextCreate(
        NULL, layout->width, layout->height, 8, 0, cs,
        kCGBitmapByteOrder32Host | kCGImageAlphaPremultipliedFirst);
    if (owned_cs) CGColorSpaceRelease(cs);
    if (!ctx) return NULL;

    CGRect canvas = CGRectMake(0.0, 0.0, (CGFloat)layout->width, (CGFloat)layout->height);
    CGContextClearRect(ctx, canvas);

    if (wallpaper_img) {
        size_t ww = CGImageGetWidth(wallpaper_img);
        size_t wh = CGImageGetHeight(wallpaper_img);
        if (ww > 0 && wh > 0) {
            CGContextSaveGState(ctx);
            CGContextClipToRect(ctx, canvas);
            CGContextSetInterpolationQuality(ctx, kCGInterpolationHigh);
            CGContextDrawImage(ctx, hex_wf_cover_rect(ww, wh, layout->width, layout->height), wallpaper_img);
            CGContextRestoreGState(ctx);
        }
    }

    CGRect win_rect = CGRectMake((CGFloat)layout->content, (CGFloat)layout->content,
                                 (CGFloat)img_w, (CGFloat)img_h);
    CGContextSaveGState(ctx);
    CGContextSetInterpolationQuality(ctx, kCGInterpolationNone);
    if (layout->shadow) {
        CGColorRef shadow_col = CGColorCreateGenericRGB(0.0, 0.0, 0.0, (CGFloat)HEX_WF_SHADOW_OPACITY);
        if (shadow_col) {
            // CoreGraphics Y points up, so a negative Y offset drops the shadow downward.
            CGContextSetShadowWithColor(ctx, CGSizeMake(0.0, -(CGFloat)layout->shadow_offset_px),
                                        (CGFloat)layout->shadow_blur_px, shadow_col);
            CGColorRelease(shadow_col);
        }
    }
    CGContextDrawImage(ctx, win_rect, window_img);
    CGContextRestoreGState(ctx);

    CGImageRef out = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    return out;
}

static inline NSString *hex_wf_wallpaper_path_main(CGDirectDisplayID display_id) {
    if (!NSApp) return nil;
    for (NSScreen *screen in [NSScreen screens]) {
        NSNumber *num = screen.deviceDescription[@"NSScreenNumber"];
        if (![num isKindOfClass:[NSNumber class]] || num.unsignedIntValue != display_id) continue;
        NSURL *url = [[NSWorkspace sharedWorkspace] desktopImageURLForScreen:screen];
        if (!url || !url.isFileURL) return nil;
        return url.path;
    }
    return nil;
}

static inline NSString *hex_wf_wallpaper_path(CGDirectDisplayID display_id) {
    if (!NSApp) return nil;
    if ([NSThread isMainThread]) {
        @autoreleasepool { return hex_wf_wallpaper_path_main(display_id); }
    }
    __block NSString *found = nil;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_main_queue(), ^{
        @autoreleasepool { found = hex_wf_wallpaper_path_main(display_id); }
        dispatch_semaphore_signal(sem);
    });
    if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(500ull * NSEC_PER_MSEC))) != 0) {
        return nil;
    }
    return found;
}

static inline CGImageRef hex_wf_copy_wallpaper_image(CGDirectDisplayID display_id) CF_RETURNS_RETAINED {
    NSString *path = hex_wf_wallpaper_path(display_id);
    if (path.length == 0) return NULL;
    const char *fs = path.fileSystemRepresentation;
    if (!fs || !fs[0]) return NULL;
    int fd = open(fs, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0) return NULL;
    struct stat st;
    if (fstat(fd, &st) != 0 || !S_ISREG(st.st_mode) || st.st_size <= 0 ||
        (uint64_t)st.st_size > HEX_WF_MAX_WALLPAPER_BYTES) {
        close(fd);
        return NULL;
    }
    size_t cap = (size_t)st.st_size;
    uint8_t *buf = (uint8_t *)malloc(cap);
    if (!buf) { close(fd); return NULL; }
    size_t off = 0;
    BOOL ok = YES;
    while (ok && off < cap) {
        ssize_t nr = read(fd, buf + off, cap - off);
        if (nr > 0) off += (size_t)nr;
        else if (nr == 0) break;
        else if (errno != EINTR) ok = NO;
    }
    close(fd);
    if (!ok || off == 0) { free(buf); return NULL; }
    NSData *data = [NSData dataWithBytesNoCopy:buf length:off freeWhenDone:YES];
    NSDictionary *opts = @{ (__bridge NSString *)kCGImageSourceShouldCache: @NO };
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data, (__bridge CFDictionaryRef)opts);
    if (!src) return NULL;
    CGImageRef img = CGImageSourceCreateImageAtIndex(src, 0, (__bridge CFDictionaryRef)opts);
    CFRelease(src);
    if (!img) return NULL;
    size_t ww = CGImageGetWidth(img), wh = CGImageGetHeight(img);
    if (ww == 0 || wh == 0 || (uint64_t)ww > HEX_WF_MAX_PIXELS / (uint64_t)wh) {
        CGImageRelease(img);
        return NULL;
    }
    return img;
}

// Consumes `src` (+1) and returns a styled (+1) CGImageRef, or `src` unchanged when
// styling is disabled or cannot be applied (never drops a shot over styling, Hex #4051).
static inline CGImageRef hex_wf_style_window_image(
    CGImageRef src CF_CONSUMED, CGDirectDisplayID display_id, double scale,
    BOOL wallpaper, uint64_t padding_pt, BOOL shadow
) CF_RETURNS_RETAINED {
    if (!src) return NULL;
    if (!wallpaper && !shadow && padding_pt == 0) return src;
    HexWindowFrameLayout layout;
    if (!hex_wf_compute_layout(CGImageGetWidth(src), CGImageGetHeight(src), scale,
                               padding_pt, shadow ? 1 : 0, &layout)) {
        return src;
    }
    if (layout.content == 0 && !wallpaper) return src;
    CGImageRef wp = wallpaper ? hex_wf_copy_wallpaper_image(display_id) : NULL;
    if (layout.content == 0 && !wp) return src;
    CGImageRef styled = hex_wf_compose_image(src, wp, &layout);
    if (wp) CGImageRelease(wp);
    if (!styled) return src;
    CGImageRelease(src);
    return styled;
}

#ifndef HEX_SC_NO_SCK
#import "screen_self_filter.h"
#import <ScreenCaptureKit/ScreenCaptureKit.h>

static inline SCContentFilter *hex_sc_display_filter_with_self(
    SCShareableContent *content, SCDisplay *display, pid_t self_pid,
    BOOL hide_desktop_icons, NSSet<NSNumber *> *allowed_self
) {
    if (!content || !display) return nil;
    if (!hide_desktop_icons) {
        NSMutableArray<SCRunningApplication *> *excluded = [NSMutableArray array];
        for (SCRunningApplication *app in content.applications) {
            if (app.processID == self_pid) [excluded addObject:app];
        }
        if (excluded.count == 0) {
            return [[SCContentFilter alloc] initWithDisplay:display excludingWindows:@[]];
        }
        NSArray<SCWindow *> *excepted = ssf_self_except_sc_windows(content.windows, self_pid, allowed_self);
        return [[SCContentFilter alloc] initWithDisplay:display excludingApplications:excluded exceptingWindows:excepted];
    }
    int has_finder_app = 0;
    for (SCRunningApplication *app in content.applications) {
        if ([app.bundleIdentifier isEqualToString:@"com.apple.finder"]) {
            has_finder_app = 1;
            break;
        }
    }
    NSArray<SCWindow *> *wins = content.windows;
    size_t count = (size_t)wins.count;
    int32_t icon_level = (int32_t)kCGDesktopIconWindowLevel;
    NSMutableArray<SCWindow *> *excluded_wins = [NSMutableArray array];
    int has_finder = has_finder_app;
    int found_icons = 0;
    for (size_t i = 0; i < count; i++) {
        SCWindow *w = wins[i];
        SCRunningApplication *owner = w.owningApplication;
        const char *bid = owner.bundleIdentifier.UTF8String;
        if (hex_sc_is_finder_bundle(bid)) has_finder = 1;
        int is_icon = hex_sc_is_finder_desktop_icon_window(bid, (int32_t)w.windowLayer, icon_level);
        int is_self_overlay = (owner != nil && owner.processID == self_pid &&
                               !ssf_is_capturable_self_window((uint32_t)w.windowID, allowed_self));
        if (is_icon) found_icons = 1;
        if (is_icon || is_self_overlay) [excluded_wins addObject:w];
    }
    if (!has_finder || !found_icons) return nil;
    return [[SCContentFilter alloc] initWithDisplay:display excludingWindows:excluded_wins];
}

static inline SCContentFilter *hex_sc_display_filter(
    SCShareableContent *content, SCDisplay *display, pid_t self_pid, BOOL hide_desktop_icons
) {
    return hex_sc_display_filter_with_self(
        content, display, self_pid, hide_desktop_icons, ssf_capturable_self_window_ids());
}
#endif // HEX_SC_NO_SCK

#endif // __OBJC__

#endif // HEX_SCREEN_CAPTURE_FRAME_H
