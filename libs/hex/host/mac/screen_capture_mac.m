#import "hex_host.h"
#import "screen_capture_frame.h"
#import "screen_ocr_mac.h"
#import "screen_picker_geom.h"
#import "screen_self_filter.h"
#import <AppKit/AppKit.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <CoreGraphics/CoreGraphics.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <pthread.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/xattr.h>
#include <unistd.h>

typedef struct {
    BOOL hide_desktop_icons;
    BOOL window_wallpaper;
    uint64_t window_padding;
    BOOL window_shadow;
} HexScreenCaptureStyle;

static pthread_mutex_t g_cap_style_mu = PTHREAD_MUTEX_INITIALIZER;
static HexScreenCaptureStyle g_cap_style = { NO, NO, 0, NO };

static HexScreenCaptureStyle hex_screen_style_snapshot(void) {
    pthread_mutex_lock(&g_cap_style_mu);
    HexScreenCaptureStyle s = g_cap_style;
    pthread_mutex_unlock(&g_cap_style_mu);
    return s;
}

uint64_t hex_mac_screen_capture_set_style(uint64_t hide_desktop_icons, uint64_t window_wallpaper,
                                          uint64_t window_padding, uint64_t window_shadow) {
    pthread_mutex_lock(&g_cap_style_mu);
    g_cap_style.hide_desktop_icons = (hide_desktop_icons != 0);
    g_cap_style.window_wallpaper = (window_wallpaper != 0);
    g_cap_style.window_padding = window_padding > HEX_WF_MAX_PADDING_PT ? HEX_WF_MAX_PADDING_PT : window_padding;
    g_cap_style.window_shadow = (window_shadow != 0);
    pthread_mutex_unlock(&g_cap_style_mu);
    return 1u;
}

static NSString *hex_screen_clean_tsv(NSString *value) {
    if (!value) return @"";
    NSString *s = [value stringByReplacingOccurrencesOfString:@"\t" withString:@""];
    s = [s stringByReplacingOccurrencesOfString:@"\r" withString:@""];
    return [s stringByReplacingOccurrencesOfString:@"\n" withString:@""];
}

@interface HexScreenImageBox : NSObject {
@public
    CGImageRef image;
    BOOL abandoned;
}
@end
@implementation HexScreenImageBox
- (void)dealloc {
    if (image) { CGImageRelease(image); image = NULL; }
}
@end

static SCShareableContent *hex_screen_shareable_content(BOOL include_desktop_windows) {
    __block SCShareableContent *content = nil;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    [SCShareableContent getShareableContentExcludingDesktopWindows:!include_desktop_windows onScreenWindowsOnly:YES
        completionHandler:^(SCShareableContent *sc, NSError *error) {
            (void)error;
            if (sc) content = sc;
            dispatch_semaphore_signal(sem);
        }];
    if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(5ull * NSEC_PER_SEC))) != 0) return nil;
    return content;
}

static CGSize hex_screen_display_scale(CGDirectDisplayID display_id) {
    CGDisplayModeRef mode = CGDisplayCopyDisplayMode(display_id);
    if (!mode) return CGSizeMake(1.0, 1.0);
    size_t pw = CGDisplayModeGetPixelWidth(mode), ph = CGDisplayModeGetPixelHeight(mode);
    size_t lw = CGDisplayModeGetWidth(mode), lh = CGDisplayModeGetHeight(mode);
    CGDisplayModeRelease(mode);
    double sx = (lw > 0 && pw > 0) ? (double)pw / (double)lw : 1.0;
    double sy = (lh > 0 && ph > 0) ? (double)ph / (double)lh : sx;
    if (!isfinite(sx) || sx <= 0.0) sx = 1.0;
    if (!isfinite(sy) || sy <= 0.0) sy = 1.0;
    return CGSizeMake(sx, sy);
}

static SCDisplay *hex_screen_display_for_rect(NSArray<SCDisplay *> *displays, CGRect rect) {
    SCDisplay *best = nil;
    CGFloat best_area = 0.0;
    for (SCDisplay *display in displays) {
        CGRect intersection = CGRectIntersection(display.frame, rect);
        if (CGRectIsNull(intersection) || CGRectIsEmpty(intersection)) continue;
        CGFloat area = intersection.size.width * intersection.size.height;
        if (area > best_area) { best_area = area; best = display; }
    }
    return best;
}

static SCDisplay *hex_screen_pick_display(NSArray<SCDisplay *> *displays, uint64_t requested_id,
                                          BOOL use_rect, CGRect rect) {
    if (displays.count == 0) return nil;
    if (requested_id != 0) {
        for (SCDisplay *display in displays) {
            if ((uint64_t)display.displayID == requested_id) return display;
        }
        return nil;
    }
    if (use_rect) {
        SCDisplay *best = hex_screen_display_for_rect(displays, rect);
        if (best) return best;
    }
    CGDirectDisplayID main_id = CGMainDisplayID();
    for (SCDisplay *display in displays) {
        if (display.displayID == main_id) return display;
    }
    return displays.firstObject;
}

static size_t hex_screen_capture_dim(double points, double scale) {
    if (!isfinite(points) || points <= 0.0) return 1u;
    if (!isfinite(scale) || scale <= 0.0) scale = 1.0;
    double px = points * scale;
    if (!isfinite(px) || px < 1.0) px = 1.0;
    if (px > 100000.0) px = 100000.0;
    return (size_t)llround(px);
}

// macOS 26+ captureScreenshot preserves WindowServer shadows on display/region stills
// when ignoreShadows = NO (Apple flipped the default to YES; legacy captureImage drops them, Hex #4126).
static CGImageRef hex_screen_capture_modern(SCContentFilter *filter, size_t width, size_t height,
                                            BOOL has_source_rect, CGRect source_rect, BOOL shows_cursor) {
#if defined(__MAC_26_0) && __MAC_OS_X_VERSION_MAX_ALLOWED >= __MAC_26_0
    if (@available(macOS 26.0, *)) {
        Class cfg_cls = NSClassFromString(@"SCScreenshotConfiguration");
        SEL cap_sel = @selector(captureScreenshotWithFilter:configuration:completionHandler:);
        if (!cfg_cls || ![SCScreenshotManager respondsToSelector:cap_sel]) return NULL;
        SCScreenshotConfiguration *scfg = [[cfg_cls alloc] init];
        if (!scfg) return NULL;
        scfg.width = (NSInteger)width;
        scfg.height = (NSInteger)height;
        scfg.showsCursor = shows_cursor;
        scfg.ignoreShadows = NO;
        scfg.ignoreClipping = NO;
        scfg.includeChildWindows = YES;
        scfg.dynamicRange = SCScreenshotDynamicRangeSDR;
        if (has_source_rect) scfg.sourceRect = source_rect;
        HexScreenImageBox *box = [[HexScreenImageBox alloc] init];
        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        [SCScreenshotManager captureScreenshotWithFilter:filter configuration:scfg
            completionHandler:^(SCScreenshotOutput *output, NSError *error) {
                @synchronized(box) {
                    if (!box->abandoned && !error && output && output.sdrImage) {
                        box->image = CGImageRetain(output.sdrImage);
                    }
                }
                dispatch_semaphore_signal(sem);
            }];
        if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(5ull * NSEC_PER_SEC))) != 0) {
            @synchronized(box) {
                box->abandoned = YES;
                if (box->image) {
                    CGImageRelease(box->image);
                    box->image = NULL;
                }
            }
            return NULL;
        }
        CGImageRef image = NULL;
        @synchronized(box) {
            image = box->image;
            box->image = NULL;
        }
        return image;
    }
#endif
    (void)filter;
    (void)width;
    (void)height;
    (void)has_source_rect;
    (void)source_rect;
    (void)shows_cursor;
    return NULL;
}

static CGImageRef hex_screen_capture_image(uint64_t mode, uint64_t display_or_wid,
                                           double x, double y, double w, double h,
                                           uint64_t scale_1x, BOOL apply_style,
                                           double *out_scale, CGRect *out_rect) {
    if (out_scale) *out_scale = 1.0;
    if (out_rect) *out_rect = CGRectZero;
    if (mode > 2) return NULL;
    if (mode == 1) {
        hex_mac_picker_discard_frozen_images();
        if (display_or_wid == 0) return NULL;
    } else if (mode == 2 && (!isfinite(x) || !isfinite(y) || !isfinite(w) || !isfinite(h) || w <= 0.0 || h <= 0.0)) {
        hex_mac_picker_discard_frozen_images();
        return NULL;
    } else {
        CGRect req_rect = (mode == 2) ? CGRectMake(x, y, w, h) : CGRectZero;
        CGImageRef frozen = hex_mac_picker_take_frozen_image(mode, display_or_wid, req_rect, scale_1x);
        if (frozen) {
            CGDirectDisplayID did = (display_or_wid != 0) ? (CGDirectDisplayID)display_or_wid : CGMainDisplayID();
            if (out_scale && !scale_1x) {
                if (display_or_wid == 0 && mode == 2) {
                    CGDirectDisplayID hit = 0;
                    uint32_t cnt = 0;
                    if (CGGetDisplaysWithRect(req_rect, 1, &hit, &cnt) == kCGErrorSuccess && cnt > 0) did = hit;
                }
                *out_scale = (double)hex_screen_display_scale(did).width;
            }
            if (out_rect) *out_rect = (mode == 2) ? req_rect : CGDisplayBounds(did);
            return frozen;
        }
    }
    if (!CGPreflightScreenCaptureAccess()) return NULL;
    HexScreenCaptureStyle style = apply_style ? hex_screen_style_snapshot() : (HexScreenCaptureStyle){ NO, NO, 0, NO };
    SCShareableContent *content = hex_screen_shareable_content(mode != 1 && style.hide_desktop_icons);
    if (!content) return NULL;

    SCContentFilter *filter = nil;
    SCStreamConfiguration *config = [[SCStreamConfiguration alloc] init];
    config.scalesToFit = YES;
    config.showsCursor = NO;
    CGDirectDisplayID win_display_id = CGMainDisplayID();
    double win_scale = 1.0;
    BOOL has_source_rect = NO;
    CGRect source_rect = CGRectZero;
    if (mode == 1) {
        SCWindow *target = nil;
        for (SCWindow *window in content.windows) {
            if ((uint64_t)window.windowID == display_or_wid) { target = window; break; }
        }
        if (!target) return NULL;
        SCRunningApplication *owner = target.owningApplication;
        if (owner && owner.processID == getpid() &&
            !ssf_is_capturable_self_window((uint32_t)target.windowID, ssf_capturable_self_window_ids())) return NULL;
        if (target.frame.size.width <= 0.0 || target.frame.size.height <= 0.0) return NULL;
        filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:target];
        SCDisplay *host = hex_screen_display_for_rect(content.displays, target.frame);
        if (!host) host = hex_screen_pick_display(content.displays, 0, NO, CGRectZero);
        if (host) win_display_id = host.displayID;
        CGSize scale = host ? hex_screen_display_scale(host.displayID) : CGSizeMake(1.0, 1.0);
        win_scale = scale_1x ? 1.0 : (double)scale.width;
        if (out_scale) *out_scale = win_scale;
        if (out_rect) *out_rect = target.frame;
        config.width = hex_screen_capture_dim((double)target.frame.size.width, scale_1x ? 1.0 : scale.width);
        config.height = hex_screen_capture_dim((double)target.frame.size.height, scale_1x ? 1.0 : scale.height);
        // Keep single-window stills pixel-exact 1:1 with window.frame (Hex #4126).
        if (@available(macOS 14.0, *)) config.ignoreShadowsSingleWindow = YES;
    } else {
        BOOL is_area = (mode == 2);
        CGRect global_rect = is_area ? CGRectMake(x, y, w, h) : CGRectZero;
        SCDisplay *display = hex_screen_pick_display(content.displays, display_or_wid, is_area, global_rect);
        if (!display) return NULL;
        filter = hex_sc_display_filter(content, display, getpid(), style.hide_desktop_icons);
        CGSize scale = hex_screen_display_scale(display.displayID);
        double mul_x = scale_1x ? 1.0 : scale.width;
        double mul_y = scale_1x ? 1.0 : scale.height;
        if (out_scale) *out_scale = mul_x;
        if (is_area) {
            CGRect local = CGRectMake(global_rect.origin.x - display.frame.origin.x,
                                      global_rect.origin.y - display.frame.origin.y,
                                      global_rect.size.width, global_rect.size.height);
            CGRect bounds = CGRectMake(0.0, 0.0, display.frame.size.width, display.frame.size.height);
            CGRect clipped = CGRectIntersection(local, bounds);
            if (CGRectIsNull(clipped) || CGRectIsEmpty(clipped)) return NULL;
            config.sourceRect = clipped;
            source_rect = clipped;
            has_source_rect = YES;
            if (out_rect) *out_rect = CGRectOffset(clipped, display.frame.origin.x, display.frame.origin.y);
            config.width = hex_screen_capture_dim((double)clipped.size.width, mul_x);
            config.height = hex_screen_capture_dim((double)clipped.size.height, mul_y);
        } else {
            if (out_rect) *out_rect = display.frame;
            config.width = hex_screen_capture_dim((double)display.width, mul_x);
            config.height = hex_screen_capture_dim((double)display.height, mul_y);
        }
    }
    if (!filter || config.width == 0 || config.height == 0) return NULL;

    if (mode != 1) {
        CGImageRef modern = hex_screen_capture_modern(filter, config.width, config.height, has_source_rect, source_rect, config.showsCursor);
        if (modern) return modern;
    }

    HexScreenImageBox *box = [[HexScreenImageBox alloc] init];
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    [SCScreenshotManager captureImageWithFilter:filter configuration:config
        completionHandler:^(CGImageRef sampleBuffer, NSError *error) {
            (void)error;
            @synchronized(box) {
                if (!box->abandoned && sampleBuffer) box->image = CGImageRetain(sampleBuffer);
            }
            dispatch_semaphore_signal(sem);
        }];
    if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(5ull * NSEC_PER_SEC))) != 0) {
        @synchronized(box) {
            box->abandoned = YES;
            if (box->image) { CGImageRelease(box->image); box->image = NULL; }
        }
        return NULL;
    }
    CGImageRef image = NULL;
    @synchronized(box) {
        image = box->image;
        box->image = NULL;
    }
    if (apply_style && mode == 1 && image) {
        image = hex_wf_style_window_image(image, win_display_id, win_scale,
                                          style.window_wallpaper, style.window_padding, style.window_shadow);
    }
    return image;
}

// Color-match captured CGImages (e.g. Display P3) into sRGB before encoding so
// pixels are converted rather than merely re-tagged, preserving alpha for PNG
// and flattening transparency onto white for JPEG (Hex #4051).
static CGImageRef hex_screen_copy_srgb_image(CGImageRef image, BOOL flatten_white) {
    if (!image) return NULL;
    size_t width = CGImageGetWidth(image);
    size_t height = CGImageGetHeight(image);
    if (width == 0 || height == 0 || width > SIZE_MAX / 4u) return NULL;
    size_t stride = width * 4u;
    if (height > SIZE_MAX / stride) return NULL;
    CGColorSpaceRef srgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!srgb) return NULL;
    CGBitmapInfo info = flatten_white
        ? (CGBitmapInfo)kCGImageAlphaNoneSkipLast
        : (CGBitmapInfo)kCGImageAlphaPremultipliedLast;
    CGContextRef ctx = CGBitmapContextCreate(NULL, width, height, 8u, stride, srgb, info);
    if (!ctx) {
        CGColorSpaceRelease(srgb);
        return NULL;
    }
    CGRect bounds = CGRectMake(0.0, 0.0, (CGFloat)width, (CGFloat)height);
    CGContextSetInterpolationQuality(ctx, kCGInterpolationNone);
    if (flatten_white) {
        CGFloat white[4] = { 1.0, 1.0, 1.0, 1.0 };
        CGContextSetFillColorSpace(ctx, srgb);
        CGContextSetFillColor(ctx, white);
        CGContextFillRect(ctx, bounds);
        CGContextSetBlendMode(ctx, kCGBlendModeNormal);
    } else {
        CGContextSetBlendMode(ctx, kCGBlendModeCopy);
    }
    CGColorSpaceRelease(srgb);
    CGContextDrawImage(ctx, bounds, image);
    CGImageRef converted = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    return converted;
}

static uint32_t hex_screen_crc32(const uint8_t *data, size_t len, uint32_t crc) {
    crc = ~crc;
    for (size_t i = 0; i < len; i++) {
        crc ^= (uint32_t)data[i];
        for (int b = 0; b < 8; b++) {
            crc = (crc >> 1) ^ ((crc & 1u) ? 0xEDB88320u : 0u);
        }
    }
    return ~crc;
}

static uint32_t hex_screen_adler32(const uint8_t *data, size_t len) {
    uint32_t a = 1u, b = 0u;
    for (size_t i = 0; i < len; i++) {
        a = (a + (uint32_t)data[i]) % 65521u;
        b = (b + a) % 65521u;
    }
    return (b << 16) | a;
}

static void hex_screen_put_be32(uint8_t dst[4], uint32_t v) {
    dst[0] = (uint8_t)((v >> 24) & 0xFFu);
    dst[1] = (uint8_t)((v >> 16) & 0xFFu);
    dst[2] = (uint8_t)((v >> 8) & 0xFFu);
    dst[3] = (uint8_t)(v & 0xFFu);
}

static NSData *hex_screen_srgb_icc_data(void) {
    static NSData *icc = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        CGColorSpaceRef srgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        if (!srgb) return;
        CFDataRef raw = CGColorSpaceCopyICCData(srgb);
        CGColorSpaceRelease(srgb);
        if (raw) icc = CFBridgingRelease(raw);
    });
    return icc;
}

static NSData *hex_screen_srgb_png_iccp_chunk(void) {
    static NSData *chunk = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSData *icc = hex_screen_srgb_icc_data();
        if (icc.length == 0 || icc.length > (1u << 20)) return;
        NSError *err = nil;
        // NSDataCompressionAlgorithmZlib emits raw DEFLATE (RFC 1951); wrap in RFC 1950 zlib for PNG iCCP.
        NSData *deflated = [icc compressedDataUsingAlgorithm:NSDataCompressionAlgorithmZlib error:&err];
        if (!deflated || deflated.length == 0) return;
        static const char kName[] = "sRGB IEC61966-2.1"; // includes trailing NUL
        static const uint8_t kType[4] = { 'i', 'C', 'C', 'P' };
        static const uint8_t kZlibHdr[2] = { 0x78u, 0x9Cu };
        uint8_t method = 0u;
        uint8_t adler_be[4];
        hex_screen_put_be32(adler_be, hex_screen_adler32((const uint8_t *)icc.bytes, (size_t)icc.length));
        NSMutableData *payload = [NSMutableData dataWithCapacity:sizeof(kName) + 1u + 2u + deflated.length + 4u];
        [payload appendBytes:kName length:sizeof(kName)];
        [payload appendBytes:&method length:1u];
        [payload appendBytes:kZlibHdr length:2u];
        [payload appendData:deflated];
        [payload appendBytes:adler_be length:4u];
        if (payload.length > 0x7FFFFFFFu) return;
        uint8_t len_be[4], crc_be[4];
        hex_screen_put_be32(len_be, (uint32_t)payload.length);
        uint32_t crc = hex_screen_crc32(kType, 4u, 0u);
        crc = hex_screen_crc32((const uint8_t *)payload.bytes, (size_t)payload.length, crc);
        hex_screen_put_be32(crc_be, crc);
        NSMutableData *built = [NSMutableData dataWithCapacity:12u + payload.length];
        [built appendBytes:len_be length:4u];
        [built appendBytes:kType length:4u];
        [built appendData:payload];
        [built appendBytes:crc_be length:4u];
        chunk = [built copy];
    });
    return chunk;
}

// ImageIO replaces kCGColorSpaceSRGB with a PNG sRGB chunk or JPEG EXIF tag instead of
// embedding the full ICC profile; splice the sRGB IEC61966-2.1 profile directly (Hex #4051).
static void hex_screen_embed_png_icc(NSMutableData *png) {
    static const uint8_t kSig[8] = { 0x89u, 'P', 'N', 'G', 0x0Du, 0x0Au, 0x1Au, 0x0Au };
    NSData *iccp = hex_screen_srgb_png_iccp_chunk();
    if (!iccp || png.length < 33u) return;
    const uint8_t *b = (const uint8_t *)png.bytes;
    size_t n = (size_t)png.length;
    if (memcmp(b, kSig, 8u) != 0) return;
    NSMutableData *rebuilt = [NSMutableData dataWithCapacity:n + iccp.length];
    [rebuilt appendBytes:b length:8u];
    size_t off = 8u;
    BOOL inserted = NO;
    while (off + 12u <= n) {
        uint32_t clen = ((uint32_t)b[off] << 24) | ((uint32_t)b[off + 1u] << 16) |
                        ((uint32_t)b[off + 2u] << 8) | (uint32_t)b[off + 3u];
        if ((size_t)clen > n - off - 12u) return;
        const uint8_t *ctype = b + off + 4u;
        size_t total = 12u + (size_t)clen;
        if (memcmp(ctype, "iCCP", 4u) == 0) return;
        // PNG forbids carrying both sRGB and iCCP chunks in the same datastream.
        if (memcmp(ctype, "sRGB", 4u) != 0) {
            [rebuilt appendBytes:b + off length:total];
        }
        if (!inserted && memcmp(ctype, "IHDR", 4u) == 0) {
            [rebuilt appendData:iccp];
            inserted = YES;
        }
        off += total;
    }
    if (inserted && off == n) [png setData:rebuilt];
}

static void hex_screen_embed_jpeg_icc(NSMutableData *jpg) {
    static const char kSig[12] = "ICC_PROFILE";
    NSData *icc = hex_screen_srgb_icc_data();
    // Single APP2 segment holds up to 65535 - 2 (len) - 12 (sig) - 2 (seq/count) = 65519 bytes.
    if (icc.length == 0 || icc.length > 65519u || jpg.length < 4u) return;
    const uint8_t *b = (const uint8_t *)jpg.bytes;
    size_t n = (size_t)jpg.length;
    if (b[0] != 0xFFu || b[1] != 0xD8u) return;
    size_t off = 2u;
    size_t insert_at = 2u;
    while (off + 4u <= n && b[off] == 0xFFu) {
        uint8_t marker = b[off + 1u];
        if (marker == 0xDAu || marker == 0xD9u) break;
        if (marker == 0xFFu) { off++; continue; }
        uint16_t slen = (uint16_t)(((uint16_t)b[off + 2u] << 8) | (uint16_t)b[off + 3u]);
        if (slen < 2u || (size_t)slen > n - off - 2u) return;
        if (marker == 0xE2u && slen >= 16u && memcmp(b + off + 4u, kSig, 12u) == 0) return;
        off += 2u + (size_t)slen;
        if (marker == 0xE0u || marker == 0xE1u) insert_at = off;
    }
    uint16_t seg_len = (uint16_t)(16u + icc.length);
    uint8_t hdr[18] = { 0xFFu, 0xE2u, (uint8_t)(seg_len >> 8), (uint8_t)(seg_len & 0xFFu) };
    memcpy(hdr + 4u, kSig, 12u);
    hdr[16] = 1u;
    hdr[17] = 1u;
    NSMutableData *seg = [NSMutableData dataWithCapacity:sizeof(hdr) + icc.length];
    [seg appendBytes:hdr length:sizeof(hdr)];
    [seg appendData:icc];
    [jpg replaceBytesInRange:NSMakeRange(insert_at, 0u) withBytes:seg.bytes length:seg.length];
}

static BOOL hex_screen_encode_image(CGImageRef image, BOOL jpeg, double quality,
                                    NSMutableData *out, double dpi) {
    if (!image || !out) return NO;
    CGImageRef srgb_image = hex_screen_copy_srgb_image(image, jpeg);
    if (!srgb_image) return NO;
    NSString *identifier = jpeg ? UTTypeJPEG.identifier : UTTypePNG.identifier;
    CGImageDestinationRef dest = CGImageDestinationCreateWithData(
        (__bridge CFMutableDataRef)out, (__bridge CFStringRef)identifier, 1, NULL);
    if (!dest) {
        CGImageRelease(srgb_image);
        return NO;
    }
    NSMutableDictionary *props = [NSMutableDictionary dictionaryWithCapacity:3];
    props[(__bridge NSString *)kCGImagePropertyDPIWidth] = @(dpi);
    props[(__bridge NSString *)kCGImagePropertyDPIHeight] = @(dpi);
    if (jpeg) {
        double q = isfinite(quality) ? quality : 0.1;
        if (q < 0.1) q = 0.1;
        if (q > 1.0) q = 1.0;
        props[(__bridge NSString *)kCGImageDestinationLossyCompressionQuality] = @(q);
    }
    CGImageDestinationAddImage(dest, srgb_image, (__bridge CFDictionaryRef)props);
    BOOL ok = CGImageDestinationFinalize(dest) ? YES : NO;
    CFRelease(dest);
    CGImageRelease(srgb_image);
    if (!ok) {
        [out setLength:0];
        return NO;
    }
    if (jpeg) hex_screen_embed_jpeg_icc(out);
    else hex_screen_embed_png_icc(out);
    return YES;
}

static const char kHexScreenCaptureXattr[] = "com.apple.metadata:kMDItemIsScreenCapture";

static NSData *hex_screen_capture_xattr_value(void) {
    static NSData *value = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSError *err = nil;
        value = [NSPropertyListSerialization dataWithPropertyList:@YES
                                                           format:NSPropertyListBinaryFormat_v1_0
                                                          options:0
                                                            error:&err];
    });
    return value;
}

// Quick Look uses Spotlight's screenshot flag to honor Retina density (Hex #4051).
// Best-effort: never follow symlinks and never fail a save on volumes without xattrs.
static void hex_screen_stamp_capture_xattr(const char *fs_path) {
    if (!fs_path || fs_path[0] == '\0') return;
    NSData *value = hex_screen_capture_xattr_value();
    if (value.length == 0) return;
    int fd = open(fs_path, O_WRONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0) return;
    struct stat st;
    if (fstat(fd, &st) == 0 && S_ISREG(st.st_mode)) {
        (void)fsetxattr(fd, kHexScreenCaptureXattr, value.bytes, (size_t)value.length, 0, 0);
    }
    close(fd);
}

static BOOL hex_screen_write_atomic(NSString *path, NSData *data) {
    if (path.length == 0 || data.length == 0) return NO;
    const char *dst_fs = path.fileSystemRepresentation;
    if (!dst_fs || dst_fs[0] == '\0') return NO;
    struct stat dst_st;
    if (lstat(dst_fs, &dst_st) == 0 && !S_ISREG(dst_st.st_mode)) return NO;
    NSString *parent = [path stringByDeletingLastPathComponent];
    if (parent.length == 0) parent = @".";
    NSError *dir_error = nil;
    if (![[NSFileManager defaultManager] createDirectoryAtPath:parent withIntermediateDirectories:YES
                                                     attributes:nil error:&dir_error]) return NO;
    if (hex_mac_write_file_atomic((const uint8_t *)dst_fs, (uint64_t)strlen(dst_fs),
                                  (const uint8_t *)data.bytes, (uint64_t)data.length, 128u * 1024u * 1024u, 1) == 0) {
        return NO;
    }
    hex_screen_stamp_capture_xattr(dst_fs);
    return YES;
}

@interface HexScreenBoolBox : NSObject {
@public
    int state; // 0=pending, 1=running, 2=done, 3=abandoned
    BOOL value;
}
@end
@implementation HexScreenBoolBox
@end

static BOOL hex_screen_run_main_bool(BOOL (^block)(void)) {
    if (!NSApp) return NO;
    if ([NSThread isMainThread]) { @autoreleasepool { return block(); } }
    HexScreenBoolBox *box = [[HexScreenBoolBox alloc] init];
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_main_queue(), ^{
        @synchronized(box) {
            if (box->state != 0) return;
            box->state = 1;
        }
        BOOL ok = NO;
        @autoreleasepool { ok = block(); }
        @synchronized(box) { box->value = ok; box->state = 2; }
        dispatch_semaphore_signal(sem);
    });
    if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(2ull * NSEC_PER_SEC))) != 0) {
        BOOL running = NO;
        @synchronized(box) {
            if (box->state == 0) { box->state = 3; return NO; }
            if (box->state == 2) return box->value;
            running = (box->state == 1);
        }
        if (running) (void)dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(5ull * NSEC_PER_SEC)));
        @synchronized(box) { return (box->state == 2) ? box->value : NO; }
    }
    @synchronized(box) { return box->value; }
}

static BOOL hex_screen_pasteboard_apply(NSData *data, BOOL jpeg, NSURL *file_url) {
    if (!NSApp) return NO;
    NSPasteboardItem *item = [[NSPasteboardItem alloc] init];
    BOOL hasAny = NO;
    if (file_url) {
        NSString *u = file_url.absoluteString;
        if (!u || ![item setString:u forType:NSPasteboardTypeFileURL]) return NO;
        hasAny = YES;
    }
    if (data.length > 0) {
        NSString *type = jpeg ? UTTypeJPEG.identifier : NSPasteboardTypePNG;
        if (![item setData:data forType:type]) return NO;
        hasAny = YES;
    }
    if (!hasAny) return NO;
    NSPasteboard *pb = [NSPasteboard generalPasteboard];
    if (!pb) return NO;
    [pb clearContents];
    return [pb writeObjects:@[item]];
}

static uint64_t hex_screen_set_clipboard(NSData *data, BOOL jpeg, NSURL *file_url) {
    return hex_screen_run_main_bool(^BOOL {
        return hex_screen_pasteboard_apply(data, jpeg, file_url);
    }) ? 1u : 0u;
}

uint64_t hex_mac_screen_cap_auth(void) {
    return CGPreflightScreenCaptureAccess() ? 2u : 0u;
}

uint64_t hex_mac_screen_cap_request_auth(void) {
    return CGRequestScreenCaptureAccess() ? 1u : 0u;
}

uint64_t hex_mac_screen_list_windows(uint8_t *out, uint64_t out_cap) {
    if (!out || out_cap == 0) return 0;
    @autoreleasepool {
        CFArrayRef raw = CGWindowListCopyWindowInfo(
            kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID);
        if (!raw) return 0;
        NSArray *windows = CFBridgingRelease(raw);
        pid_t self_pid = getpid();
        uint64_t written = 0;
        for (NSDictionary *info in windows) {
            if (![info isKindOfClass:[NSDictionary class]]) continue;
            NSNumber *pid_num = info[(__bridge NSString *)kCGWindowOwnerPID];
            NSNumber *layer_num = info[(__bridge NSString *)kCGWindowLayer];
            NSNumber *wid_num = info[(__bridge NSString *)kCGWindowNumber];
            if (![pid_num isKindOfClass:[NSNumber class]] ||
                ![layer_num isKindOfClass:[NSNumber class]] ||
                ![wid_num isKindOfClass:[NSNumber class]]) continue;
            if (layer_num.intValue != 0) continue;
            if (pid_num.intValue == self_pid && !ssf_is_capturable_self_cg(info, self_pid)) continue;
            NSDictionary *bounds_dict = info[(__bridge NSString *)kCGWindowBounds];
            CGRect rect = CGRectZero;
            if (![bounds_dict isKindOfClass:[NSDictionary class]] ||
                !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)bounds_dict, &rect)) continue;
            if (!isfinite(rect.origin.x) || !isfinite(rect.origin.y) ||
                !isfinite(rect.size.width) || !isfinite(rect.size.height)) continue;
            if (rect.size.width < 20.0 || rect.size.height < 20.0) continue;
            id owner_obj = info[(__bridge NSString *)kCGWindowOwnerName];
            id title_obj = info[(__bridge NSString *)kCGWindowName];
            NSString *owner = [owner_obj isKindOfClass:[NSString class]]
                ? hex_screen_clean_tsv((NSString *)owner_obj) : @"";
            NSString *title = [title_obj isKindOfClass:[NSString class]]
                ? hex_screen_clean_tsv((NSString *)title_obj) : @"";
            long long rx = llround((double)rect.origin.x), ry = llround((double)rect.origin.y);
            long long rw = llround((double)rect.size.width), rh = llround((double)rect.size.height);
            NSString *line = [NSString stringWithFormat:@"%llu\t%d\t%lld\t%lld\t%lld\t%lld\t%@\t%@\n",
                              (unsigned long long)wid_num.unsignedLongLongValue,
                              pid_num.intValue, rx, ry, rw, rh, owner, title];
            NSData *line_data = [line dataUsingEncoding:NSUTF8StringEncoding];
            if (!line_data) continue;
            uint64_t need = (uint64_t)line_data.length;
            if (need > out_cap - written) break;
            memcpy(out + written, line_data.bytes, (size_t)need);
            written += need;
        }
        return written;
    }
}

uint64_t hex_mac_screen_capture_png(uint64_t mode, uint64_t display_or_wid,
                                    double x, double y, double w, double h,
                                    uint64_t format_jpeg, uint64_t jpeg_quality,
                                    uint64_t scale_1x, uint64_t copy_clip,
                                    const uint8_t *out_path, uint64_t out_len) {
    @autoreleasepool {
        if (out_len > 0 && !out_path) return 0;
        NSString *path = nil;
        if (out_path && out_len > 0) {
            if (out_len > 4096 || memchr(out_path, 0, (size_t)out_len) != NULL) return 0;
            path = [[NSString alloc] initWithBytes:out_path length:(NSUInteger)out_len
                                          encoding:NSUTF8StringEncoding];
            if (!path || path.length == 0) return 0;
        }
        if (!path && !copy_clip) return 0;
        if (copy_clip && !NSApp) return 0;
        BOOL jpeg = (format_jpeg != 0);
        double quality = (double)jpeg_quality / 100.0;
        double cap_scale = 1.0;
        CGRect cap_rect = CGRectZero;
        CGImageRef image = hex_screen_capture_image(mode, display_or_wid, x, y, w, h, scale_1x, YES, &cap_scale, &cap_rect);
        if (!image) return 0;
        typedef void (*TsfNoteFn)(const char *, CGRect, int);
        static TsfNoteFn note_fn = NULL;
        static dispatch_once_t note_once;
        dispatch_once(&note_once, ^{ note_fn = (TsfNoteFn)dlsym(RTLD_DEFAULT, "tsf_note_captured_rect"); });
        if (note_fn) note_fn(NULL, cap_rect, 1);
        NSMutableData *encoded = [NSMutableData data];
        BOOL encoded_ok = hex_screen_encode_image(image, jpeg, quality, encoded,
                                                  hex_screen_dpi_for_scale(cap_scale, scale_1x));
        CGImageRelease(image);
        if (!encoded_ok || encoded.length == 0) return 0;
        NSURL *saved_url = nil;
        if (path) {
            if (!hex_screen_write_atomic(path, encoded)) return 0;
            if (note_fn) note_fn(path.UTF8String, cap_rect, 0);
            saved_url = [NSURL fileURLWithPath:path];
        }
        if (copy_clip && !hex_screen_set_clipboard(encoded, jpeg, saved_url)) return 0;
        return 1;
    }
}

CGImageRef hex_screen_capture_image_for_ocr(uint64_t mode, uint64_t display_or_wid,
                                            double x, double y, double w, double h) {
    return hex_screen_capture_image(mode, display_or_wid, x, y, w, h, 0u, NO, NULL, NULL);
}

uint64_t hex_mac_pb_write_file(const uint8_t *path, uint64_t len) {
    if (!NSApp || !path || len == 0 || len > 4096 || memchr(path, 0, (size_t)len) != NULL) return 0;
    @autoreleasepool {
        NSString *p = [[NSString alloc] initWithBytes:path length:(NSUInteger)len encoding:NSUTF8StringEncoding];
        if (p.length == 0) return 0;
        struct stat st;
        const char *fs = p.fileSystemRepresentation;
        if (!fs || !fs[0]) return 0;
        int rfd = open(fs, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK);
        if (rfd < 0) return 0;
        if (fstat(rfd, &st) != 0 || !S_ISREG(st.st_mode)) { close(rfd); return 0; }
        NSURL *u = [NSURL fileURLWithPath:p];
        NSString *ext = p.pathExtension.lowercaseString;
        NSData *img = nil;
        BOOL jpeg = NO;
        if (([ext isEqualToString:@"png"] || [ext isEqualToString:@"jpg"] || [ext isEqualToString:@"jpeg"]) && st.st_size > 0 && st.st_size <= 64 * 1024 * 1024) {
            size_t cap = (size_t)st.st_size;
            uint8_t *buf = (uint8_t *)malloc(cap);
            size_t off = 0; BOOL read_ok = (buf != NULL);
            while (read_ok) {
                uint8_t extra = 0;
                ssize_t nr = read(rfd, off < cap ? buf + off : &extra, off < cap ? cap - off : 1u);
                if (nr > 0) { if (off >= cap) { read_ok = NO; break; } off += (size_t)nr; }
                else if (nr == 0) break;
                else if (errno != EINTR) { read_ok = NO; break; }
            }
            if (read_ok && off > 0) { img = [NSData dataWithBytesNoCopy:buf length:off freeWhenDone:YES]; jpeg = ![ext isEqualToString:@"png"]; }
            else { free(buf); }
        }
        close(rfd);
        return hex_screen_run_main_bool(^BOOL {
            return hex_screen_pasteboard_apply(img, jpeg, u);
        }) ? 1u : 0u;
    }
}
