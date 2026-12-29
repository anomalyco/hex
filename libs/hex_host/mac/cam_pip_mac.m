// Crash-safe floating Camera PiP overlay for screen recording (Hex #4260).
// Guards every AVCaptureDevice access behind an explicit NSCameraUsageDescription
// check in Info.plist so builds without the usage key never trigger TCC SIGABRT.
#import "hex_glass_kit.h"
#import "hex_host.h"
#import "cam_track_writer.h"
#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <dispatch/dispatch.h>
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

static NSString *const kHexCamPipTitle = @"HexCameraPiP";
static const double kHexCamMin = 64.0, kHexCamMax = 600.0, kHexCamDef = 180.0, kHexCamInset = 48.0;
static const double kHexCamSelInset = 12.0;

static pthread_mutex_t g_cam_mu = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_cam_gen = 0;
static bool g_cam_want_visible = false;
static char g_cam_uid[256];
static uint64_t g_cam_req_shape = 0;
static double g_cam_req_ax = 48.0, g_cam_req_ay = 48.0, g_cam_req_size = 180.0;
static bool g_cam_has_sel = false;
static CGRect g_cam_sel_quartz = { { 0.0, 0.0 }, { 0.0, 0.0 } };
static atomic_bool g_cam_auth_requested = false;

// Owned strictly by hex_cam_session_queue().
static AVCaptureSession *g_cam_session = nil;
static uint64_t g_cam_session_gen = 0;

static dispatch_queue_t hex_cam_session_queue(void) {
    static dispatch_queue_t q;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ q = dispatch_queue_create("com.bloodhex.cam_pip.session", DISPATCH_QUEUE_SERIAL); });
    return q;
}

static BOOL hex_cam_has_usage_description(void) {
    id val = [[NSBundle mainBundle] objectForInfoDictionaryKey:@"NSCameraUsageDescription"];
    return [val isKindOfClass:[NSString class]] && ((NSString *)val).length > 0;
}

static BOOL hex_cam_gen_matches(uint64_t gen) {
    pthread_mutex_lock(&g_cam_mu);
    BOOL ok = (g_cam_want_visible && g_cam_gen == gen);
    pthread_mutex_unlock(&g_cam_mu);
    return ok;
}

static void hex_cam_stop_session_locked_q(void) {
    if (!g_cam_session) return;
    [g_cam_session stopRunning];
    g_cam_session = nil;
    g_cam_session_gen = 0;
}

static void hex_cam_geometry(uint64_t shape, double size_pt, CGFloat *w, CGFloat *h, CGFloat *r) {
    double s = (isfinite(size_pt) && size_pt > 0.0) ? size_pt : kHexCamDef;
    s = fmin(fmax(s, kHexCamMin), kHexCamMax);
    uint64_t kind = shape % 3u;
    if (kind == 1u) {
        *w = (CGFloat)round(s); *h = (CGFloat)round(s); *r = 24.0;
    } else if (kind == 2u) {
        *w = (CGFloat)round(s * 0.78); *h = (CGFloat)round(s * 1.12); *r = 24.0;
    } else {
        *w = (CGFloat)round(s); *h = (CGFloat)round(s); *r = *w * 0.5;
    }
}

static NSPoint hex_cam_clamp(NSPoint org, NSSize sz, NSRect b) {
    CGFloat minX = NSMinX(b), maxX = fmax(minX, NSMaxX(b) - sz.width);
    CGFloat minY = NSMinY(b), maxY = fmax(minY, NSMaxY(b) - sz.height);
    return NSMakePoint(round(fmin(fmax(org.x, minX), maxX)), round(fmin(fmax(org.y, minY), maxY)));
}

static BOOL hex_cam_valid_rect(CGRect r) {
    return isfinite(r.origin.x) && isfinite(r.origin.y) &&
           isfinite(r.size.width) && isfinite(r.size.height) &&
           r.size.width > 0.0 && r.size.height > 0.0;
}

// Converts a Quartz global rect (top-left origin on main display) to Cocoa screen coordinates (bottom-left).
static NSRect hex_cam_quartz_to_cocoa(CGRect q, CGFloat mainH) {
    return NSMakeRect(q.origin.x, mainH - (q.origin.y + q.size.height), q.size.width, q.size.height);
}

// Computes the PiP frame in Cocoa coordinates, placed in the lower-left of the active recording
// selection rect when present (shrinking gracefully for small selections), clamped to visibleFrame.
static NSRect hex_cam_place_rect(uint64_t shape, double size_pt, double ax, double ay,
                                 BOOL hasSel, CGRect selQuartz, CGFloat mainH,
                                 NSRect visibleFrame, CGFloat *outRadius) {
    double req = (isfinite(size_pt) && size_pt > 0.0) ? size_pt : kHexCamDef;
    BOOL useSel = hasSel && hex_cam_valid_rect(selQuartz) && isfinite(mainH) && mainH > 0.0;
    if (useSel) {
        double maxFit = fmin((double)selQuartz.size.width * 0.35, (double)selQuartz.size.height * 0.35);
        double maxInner = fmin((double)selQuartz.size.width, (double)selQuartz.size.height) - 2.0 * kHexCamSelInset;
        double cap = fmax(kHexCamMin, fmin(maxFit, maxInner));
        if (req > cap) req = cap;
    }
    CGFloat w = 0.0, h = 0.0, r = 0.0;
    hex_cam_geometry(shape, req, &w, &h, &r);
    if (outRadius) *outRadius = r;
    NSPoint desired;
    if (useSel) {
        NSRect sc = hex_cam_quartz_to_cocoa(selQuartz, mainH);
        desired = NSMakePoint(NSMinX(sc) + (CGFloat)kHexCamSelInset, NSMinY(sc) + (CGFloat)kHexCamSelInset);
    } else {
        double ix = isfinite(ax) ? ax : kHexCamInset;
        double iy = isfinite(ay) ? ay : kHexCamInset;
        desired = NSMakePoint(NSMinX(visibleFrame) + (CGFloat)ix, NSMinY(visibleFrame) + (CGFloat)iy);
    }
    NSPoint org = hex_cam_clamp(desired, NSMakeSize(w, h), visibleFrame);
    return NSMakeRect(org.x, org.y, w, h);
}

@interface HexCamPipPanel : NSPanel
@end
@implementation HexCamPipPanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface HexCamPipView : NSView
@property (nonatomic, strong, nullable) AVCaptureVideoPreviewLayer *previewLayer;
@property (nonatomic, assign) BOOL dragging;
@property (nonatomic, assign) NSPoint dragStartScreen, dragStartOrigin;
@property (nonatomic, copy, nullable) void (^onDragged)(NSPoint origin);
@end

@implementation HexCamPipView
- (instancetype)initWithFrame:(NSRect)frame {
    if (!(self = [super initWithFrame:frame])) return nil;
    self.wantsLayer = YES;
    self.layer.masksToBounds = YES;
    self.layer.borderWidth = 0.5;
    self.layer.borderColor = hg_white(0.30).CGColor;
    self.layer.backgroundColor = hg_rgba(HG_SMOKE, 1.0).CGColor;
    AVCaptureVideoPreviewLayer *pl = [[AVCaptureVideoPreviewLayer alloc] init];
    pl.videoGravity = AVLayerVideoGravityResizeAspectFill;
    pl.anchorPoint = CGPointMake(0.5, 0.5);
    pl.transform = CATransform3DMakeScale(-1.0, 1.0, 1.0);
    [self.layer addSublayer:pl];
    _previewLayer = pl;
    return self;
}
- (BOOL)acceptsFirstMouse:(NSEvent *)event { (void)event; return YES; }
- (void)layout {
    [super layout];
    if (!self.previewLayer) return;
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    self.previewLayer.bounds = self.bounds;
    self.previewLayer.position = CGPointMake(NSMidX(self.bounds), NSMidY(self.bounds));
    [CATransaction commit];
}
- (void)mouseDown:(NSEvent *)event {
    (void)event;
    self.dragging = YES;
    self.dragStartScreen = NSEvent.mouseLocation;
    self.dragStartOrigin = self.window.frame.origin;
}
- (void)mouseDragged:(NSEvent *)event {
    (void)event;
    if (!self.dragging || !self.window) return;
    NSPoint cur = NSEvent.mouseLocation;
    NSScreen *scr = self.window.screen ?: NSScreen.mainScreen ?: NSScreen.screens.firstObject;
    NSRect sf = scr ? scr.frame : NSMakeRect(0, 0, 1440, 900);
    NSPoint next = hex_cam_clamp(
        NSMakePoint(self.dragStartOrigin.x + cur.x - self.dragStartScreen.x,
                    self.dragStartOrigin.y + cur.y - self.dragStartScreen.y),
        self.window.frame.size, sf);
    [self.window setFrameOrigin:next];
    if (self.onDragged) self.onDragged(next);
}
- (void)mouseUp:(NSEvent *)event { (void)event; self.dragging = NO; }
@end

// Owned strictly by the main thread.
@interface HexCamPipCtrl : NSObject
@property (nonatomic, strong, nullable) HexCamPipPanel *panel;
@property (nonatomic, strong, nullable) HexCamPipView *view;
@property (nonatomic, assign) BOOL hasUserOrigin;
@property (nonatomic, assign) NSPoint userOrigin;
@property (nonatomic, assign) uint8_t shape;
@end
@implementation HexCamPipCtrl
@end

static HexCamPipCtrl *g_cam_ctrl = nil;

static void hex_cam_teardown_main(void) {
    ctw_note_layout(false, 0, CGRectZero, 0.0);
    if (!g_cam_ctrl) return;
    g_cam_ctrl.view.previewLayer.session = nil;
    [g_cam_ctrl.panel orderOut:nil];
    [g_cam_ctrl.panel close];
    g_cam_ctrl.panel = nil;
    g_cam_ctrl.view = nil;
    g_cam_ctrl = nil;
}

// Comes up out of its middle the first time there is a picture to show, and only then.
static void hex_cam_show_main(void) {
    BOOL first = !g_cam_ctrl.panel.isVisible;
    [g_cam_ctrl.panel orderFrontRegardless];
    if (first) hg_enter(g_cam_ctrl.view, 0.86, 0.0);
    CGFloat mainH = CGDisplayBounds(CGMainDisplayID()).size.height;
    ctw_note_layout(true, g_cam_ctrl.shape, g_cam_ctrl.panel.frame, mainH);
}

static void hex_cam_apply_layout_main(uint64_t shape, double ax, double ay, double size_pt) {
    if (!NSApp) return;
    CGFloat w = 0.0, h = 0.0, r = 0.0;
    hex_cam_geometry(shape, size_pt, &w, &h, &r);
    if (!g_cam_ctrl) {
        g_cam_ctrl = [[HexCamPipCtrl alloc] init];
        HexCamPipPanel *p = [[HexCamPipPanel alloc]
            initWithContentRect:NSMakeRect(0, 0, w, h)
                      styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                        backing:NSBackingStoreBuffered defer:NO];
        p.title = kHexCamPipTitle;
        p.opaque = NO; p.backgroundColor = NSColor.clearColor; p.hasShadow = YES;
        p.level = NSFloatingWindowLevel;
        // Excluded from ScreenCaptureKit (even when opened mid-take or when
        // show_overlays_in_recordings is enabled); recorded separately to <video>.hex-camera.mp4.
        p.sharingType = NSWindowSharingNone;
        p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                               NSWindowCollectionBehaviorFullScreenAuxiliary |
                               NSWindowCollectionBehaviorTransient | NSWindowCollectionBehaviorIgnoresCycle;
        p.hidesOnDeactivate = NO; p.movable = NO; p.releasedWhenClosed = NO;
        HexCamPipView *v = [[HexCamPipView alloc] initWithFrame:NSMakeRect(0, 0, w, h)];
        v.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        __weak HexCamPipCtrl *wctrl = g_cam_ctrl;
        v.onDragged = ^(NSPoint org) {
            HexCamPipCtrl *sc = wctrl;
            if (sc) {
                sc.hasUserOrigin = YES;
                sc.userOrigin = org;
                if (sc.panel && sc.panel.isVisible) {
                    CGFloat mh = CGDisplayBounds(CGMainDisplayID()).size.height;
                    ctw_note_layout(true, sc.shape, sc.panel.frame, mh);
                }
            }
        };
        p.contentView = v; g_cam_ctrl.panel = p; g_cam_ctrl.view = v;
    }
    BOOL hasSel = NO;
    CGRect selQ = CGRectZero;
    pthread_mutex_lock(&g_cam_mu);
    hasSel = g_cam_has_sel;
    selQ = g_cam_sel_quartz;
    pthread_mutex_unlock(&g_cam_mu);
    CGFloat mainH = CGDisplayBounds(CGMainDisplayID()).size.height;
    NSScreen *scr = nil;
    if (hasSel && hex_cam_valid_rect(selQ) && isfinite(mainH) && mainH > 0.0) {
        NSRect sc = hex_cam_quartz_to_cocoa(selQ, mainH);
        double bestArea = 0.0;
        for (NSScreen *s in NSScreen.screens) {
            NSRect inter = NSIntersectionRect(s.frame, sc);
            double a = (double)inter.size.width * (double)inter.size.height;
            if (a > bestArea) { bestArea = a; scr = s; }
        }
    }
    if (!scr) scr = g_cam_ctrl.panel.screen ?: NSScreen.mainScreen ?: NSScreen.screens.firstObject;
    NSRect vf = scr ? scr.visibleFrame : NSMakeRect(0, 0, 1440, 900);
    NSRect placed = hex_cam_place_rect(shape, size_pt, ax, ay, hasSel, selQ, mainH, vf, &r);
    w = placed.size.width;
    h = placed.size.height;
    NSPoint org = g_cam_ctrl.hasUserOrigin ? hex_cam_clamp(g_cam_ctrl.userOrigin, NSMakeSize(w, h), vf) : placed.origin;
    if (g_cam_ctrl.hasUserOrigin) g_cam_ctrl.userOrigin = org;
    g_cam_ctrl.shape = (uint8_t)(shape % 3u);
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    g_cam_ctrl.view.layer.cornerRadius = r;
    g_cam_ctrl.view.layer.cornerCurve = ((shape % 3u) == 0u) ? kCACornerCurveCircular : kCACornerCurveContinuous;
    [g_cam_ctrl.panel setFrame:NSMakeRect(org.x, org.y, w, h) display:YES];
    g_cam_ctrl.view.frame = NSMakeRect(0, 0, w, h);
    [g_cam_ctrl.view layout];
    [CATransaction commit];
    [g_cam_ctrl.panel invalidateShadow];
    if (g_cam_ctrl.view.previewLayer.session) hex_cam_show_main();
}

static void hex_cam_start_session_async(uint64_t gen) {
    dispatch_async(hex_cam_session_queue(), ^{ @autoreleasepool {
        if (!hex_cam_gen_matches(gen) || !hex_cam_has_usage_description()) return;
        if ([AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo] != AVAuthorizationStatusAuthorized) return;
        if (g_cam_session && g_cam_session_gen == gen) {
            AVCaptureSession *existing = g_cam_session;
            dispatch_async(dispatch_get_main_queue(), ^{
                if (!hex_cam_gen_matches(gen) || !g_cam_ctrl) return;
                g_cam_ctrl.view.previewLayer.session = existing;
                hex_cam_show_main();
            });
            return;
        }
        hex_cam_stop_session_locked_q();
        char uidBuf[256];
        pthread_mutex_lock(&g_cam_mu);
        memcpy(uidBuf, g_cam_uid, sizeof(uidBuf));
        pthread_mutex_unlock(&g_cam_mu);
        uidBuf[sizeof(uidBuf) - 1u] = '\0';
        AVCaptureDevice *dev = nil;
        if (uidBuf[0] != '\0') {
            NSString *uidStr = [NSString stringWithUTF8String:uidBuf];
            AVCaptureDevice *cand = uidStr.length ? [AVCaptureDevice deviceWithUniqueID:uidStr] : nil;
            if (cand && [cand hasMediaType:AVMediaTypeVideo]) dev = cand;
        }
        if (!dev) dev = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
        NSError *err = nil;
        AVCaptureDeviceInput *input = dev ? [AVCaptureDeviceInput deviceInputWithDevice:dev error:&err] : nil;
        AVCaptureSession *sess = [[AVCaptureSession alloc] init];
        if ([sess canSetSessionPreset:AVCaptureSessionPreset640x480]) sess.sessionPreset = AVCaptureSessionPreset640x480;
        if (!input || ![sess canAddInput:input]) {
            dispatch_async(dispatch_get_main_queue(), ^{ if (hex_cam_gen_matches(gen)) hex_cam_teardown_main(); });
            return;
        }
        [sess addInput:input];
        ctw_attach_output(sess);
        [sess startRunning];
        if (!hex_cam_gen_matches(gen)) { [sess stopRunning]; return; }
        g_cam_session = sess;
        g_cam_session_gen = gen;
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!hex_cam_gen_matches(gen) || !g_cam_ctrl) return;
            g_cam_ctrl.view.previewLayer.session = sess;
            hex_cam_show_main();
        });
    } });
}

// Main-thread-only query for the active camera PiP panel frame (AppKit screen points).
BOOL hex_cam_pip_active_frame(CGRect *out);
BOOL hex_cam_pip_active_frame(CGRect *out) {
    if (!g_cam_ctrl || !g_cam_ctrl.panel) return NO;
    NSRect f = g_cam_ctrl.panel.frame;
    if (NSIsEmptyRect(f)) return NO;
    if (out) *out = f;
    return YES;
}

// Internal macOS hook called by screen_rec_mac.m (Quartz global coords; zero/empty clears).
void hex_cam_pip_set_selection_rect(double x, double y, double w, double h) {
    CGRect r = CGRectMake((CGFloat)x, (CGFloat)y, (CGFloat)w, (CGFloat)h);
    bool valid = hex_cam_valid_rect(r);
    uint64_t gen = 0, shape = 0;
    double ax = kHexCamInset, ay = kHexCamInset, sz = kHexCamDef;
    bool relayout = false;
    pthread_mutex_lock(&g_cam_mu);
    g_cam_has_sel = valid;
    g_cam_sel_quartz = valid ? r : CGRectZero;
    if (valid && g_cam_want_visible) {
        relayout = true;
        gen = g_cam_gen;
        shape = g_cam_req_shape;
        ax = g_cam_req_ax;
        ay = g_cam_req_ay;
        sz = g_cam_req_size;
    }
    pthread_mutex_unlock(&g_cam_mu);
    if (relayout && NSApp) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (hex_cam_gen_matches(gen) && g_cam_ctrl && !g_cam_ctrl.hasUserOrigin) {
                hex_cam_apply_layout_main(shape, ax, ay, sz);
            }
        });
    }
}

static void hex_cam_handle_auth_result(BOOL granted) {
    atomic_store(&g_cam_auth_requested, false);
    if (!granted) {
        pthread_mutex_lock(&g_cam_mu);
        if (g_cam_want_visible) {
            g_cam_want_visible = false;
            ++g_cam_gen;
        }
        pthread_mutex_unlock(&g_cam_mu);
        hex_mac_wake_ui();
        return;
    }
    dispatch_async(dispatch_get_main_queue(), ^{
        uint64_t gen = 0, shape = 0;
        double ax = kHexCamInset, ay = kHexCamInset, sz = kHexCamDef;
        bool openNow = false;
        pthread_mutex_lock(&g_cam_mu);
        if (g_cam_want_visible) {
            openNow = true;
            gen = g_cam_gen;
            shape = g_cam_req_shape;
            ax = g_cam_req_ax;
            ay = g_cam_req_ay;
            sz = g_cam_req_size;
        }
        pthread_mutex_unlock(&g_cam_mu);
        if (openNow && NSApp) {
            hex_cam_apply_layout_main(shape, ax, ay, sz);
            hex_cam_start_session_async(gen);
        }
        hex_mac_wake_ui();
    });
}

uint64_t hex_mac_cam_pip_set(uint64_t visible, uint64_t frame_shape, double anchor_x, double anchor_y, double size_pt) {
    if (visible == 0u) {
        pthread_mutex_lock(&g_cam_mu);
        g_cam_want_visible = false;
        ++g_cam_gen;
        pthread_mutex_unlock(&g_cam_mu);
        ctw_note_layout(false, 0, CGRectZero, 0.0);
        if (NSApp) dispatch_async(dispatch_get_main_queue(), ^{ hex_cam_teardown_main(); });
        dispatch_async(hex_cam_session_queue(), ^{ hex_cam_stop_session_locked_q(); });
        return 1u;
    }
    if (!NSApp || !hex_cam_has_usage_description()) return 0u;
    AVAuthorizationStatus st = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
    if (st == AVAuthorizationStatusNotDetermined) {
        pthread_mutex_lock(&g_cam_mu);
        if (!g_cam_want_visible) { g_cam_want_visible = true; ++g_cam_gen; }
        g_cam_req_shape = frame_shape;
        g_cam_req_ax = anchor_x;
        g_cam_req_ay = anchor_y;
        g_cam_req_size = size_pt;
        pthread_mutex_unlock(&g_cam_mu);
        bool expected = false;
        if (atomic_compare_exchange_strong(&g_cam_auth_requested, &expected, true)) {
            [AVCaptureDevice requestAccessForMediaType:AVMediaTypeVideo completionHandler:^(BOOL granted) {
                hex_cam_handle_auth_result(granted);
            }];
        }
        return 1u;
    }
    if (st != AVAuthorizationStatusAuthorized) return 0u;
    pthread_mutex_lock(&g_cam_mu);
    if (!g_cam_want_visible) { g_cam_want_visible = true; ++g_cam_gen; }
    g_cam_req_shape = frame_shape;
    g_cam_req_ax = anchor_x;
    g_cam_req_ay = anchor_y;
    g_cam_req_size = size_pt;
    uint64_t gen = g_cam_gen;
    pthread_mutex_unlock(&g_cam_mu);
    dispatch_async(dispatch_get_main_queue(), ^{
        if (hex_cam_gen_matches(gen)) hex_cam_apply_layout_main(frame_shape, anchor_x, anchor_y, size_pt);
    });
    hex_cam_start_session_async(gen);
    return 1u;
}

static NSString *hex_cam_sanitize_field(NSString *raw) {
    NSString *t = [raw stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if (!t.length) return @"";
    NSCharacterSet *bad = [NSCharacterSet characterSetWithCharactersInString:@"\t\r\n"];
    return [[t componentsSeparatedByCharactersInSet:bad] componentsJoinedByString:@" "];
}

uint64_t hex_mac_cam_pip_list_tsv(uint8_t *out, uint64_t cap) {
    if (!out || cap == 0u || !hex_cam_has_usage_description()) return 0u;
    @autoreleasepool {
        AVAuthorizationStatus st = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
        if (st == AVAuthorizationStatusDenied || st == AVAuthorizationStatusRestricted) return 0u;
        NSMutableArray<AVCaptureDeviceType> *types = [NSMutableArray arrayWithObject:AVCaptureDeviceTypeBuiltInWideAngleCamera];
#if defined(__MAC_14_0)
        if (@available(macOS 14.0, *)) {
            [types addObject:AVCaptureDeviceTypeExternal];
            [types addObject:AVCaptureDeviceTypeContinuityCamera];
        }
#endif
        AVCaptureDeviceDiscoverySession *sess = [AVCaptureDeviceDiscoverySession
            discoverySessionWithDeviceTypes:types mediaType:AVMediaTypeVideo position:AVCaptureDevicePositionUnspecified];
        NSMutableString *tsv = [NSMutableString string];
        NSMutableSet<NSString *> *seen = [NSMutableSet set];
        for (AVCaptureDevice *d in sess.devices) {
            NSString *uid = hex_cam_sanitize_field(d.uniqueID ?: @"");
            NSString *name = hex_cam_sanitize_field(d.localizedName ?: @"");
            if (!uid.length || !name.length || [seen containsObject:uid]) continue;
            [seen addObject:uid];
            [tsv appendFormat:@"%@\t%@\n", uid, name];
        }
        const char *utf8 = tsv.UTF8String;
        if (!utf8) return 0u;
        uint64_t len = (uint64_t)strlen(utf8);
        uint64_t n = hex_utf8_safe_prefix(utf8, len, cap);
        if (n > 0u) memcpy(out, utf8, (size_t)n);
        return n;
    }
}

uint64_t hex_mac_cam_pip_set_device_uid(const uint8_t *uid, uint64_t len) {
    if (!uid && len > 0u) return 0u;
    if (len > 0u && memchr(uid, 0, (size_t)len) != NULL) return 0u;
    char next[sizeof(g_cam_uid)];
    memset(next, 0, sizeof(next));
    if (len > 0u) {
        uint64_t n = hex_utf8_safe_prefix((const char *)uid, len, sizeof(next) - 1u);
        if (n > 0u) memcpy(next, uid, (size_t)n);
        next[n] = '\0';
    }
    bool restart = false;
    uint64_t gen = 0u;
    pthread_mutex_lock(&g_cam_mu);
    if (strcmp(g_cam_uid, next) != 0) {
        memcpy(g_cam_uid, next, sizeof(g_cam_uid));
        if (g_cam_want_visible) {
            gen = ++g_cam_gen;
            restart = true;
        }
    }
    pthread_mutex_unlock(&g_cam_mu);
    if (restart) hex_cam_start_session_async(gen);
    return 1u;
}
