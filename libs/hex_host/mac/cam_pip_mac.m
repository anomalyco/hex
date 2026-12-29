// Crash-safe floating Camera PiP overlay for screen recording (Hex #4260).
// Guards every AVCaptureDevice access behind an explicit NSCameraUsageDescription
// check in Info.plist so builds without the usage key never trigger TCC SIGABRT.
#import "hex_glass_kit.h"
#import "hex_host.h"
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

static pthread_mutex_t g_cam_mu = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_cam_gen = 0;
static bool g_cam_want_visible = false;
static char g_cam_uid[256];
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
@end
@implementation HexCamPipCtrl
@end

static HexCamPipCtrl *g_cam_ctrl = nil;

static void hex_cam_teardown_main(void) {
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
        // Captured by screen recording (screen_rec_mac.m skips kHexCamPipTitle).
        p.sharingType = NSWindowSharingReadOnly;
        p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                               NSWindowCollectionBehaviorFullScreenAuxiliary |
                               NSWindowCollectionBehaviorTransient | NSWindowCollectionBehaviorIgnoresCycle;
        p.hidesOnDeactivate = NO; p.movable = NO; p.releasedWhenClosed = NO;
        HexCamPipView *v = [[HexCamPipView alloc] initWithFrame:NSMakeRect(0, 0, w, h)];
        v.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        __weak HexCamPipCtrl *wctrl = g_cam_ctrl;
        v.onDragged = ^(NSPoint org) {
            HexCamPipCtrl *sc = wctrl;
            if (sc) { sc.hasUserOrigin = YES; sc.userOrigin = org; }
        };
        p.contentView = v; g_cam_ctrl.panel = p; g_cam_ctrl.view = v;
    }
    NSScreen *scr = g_cam_ctrl.panel.screen ?: NSScreen.mainScreen ?: NSScreen.screens.firstObject;
    NSRect vf = scr ? scr.visibleFrame : NSMakeRect(0, 0, 1440, 900);
    double ix = isfinite(ax) ? ax : kHexCamInset, iy = isfinite(ay) ? ay : kHexCamInset;
    NSPoint desired = g_cam_ctrl.hasUserOrigin ? g_cam_ctrl.userOrigin
                                               : NSMakePoint(NSMinX(vf) + (CGFloat)ix, NSMinY(vf) + (CGFloat)iy);
    NSPoint org = hex_cam_clamp(desired, NSMakeSize(w, h), vf);
    if (g_cam_ctrl.hasUserOrigin) g_cam_ctrl.userOrigin = org;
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

uint64_t hex_mac_cam_pip_set(uint64_t visible, uint64_t frame_shape, double anchor_x, double anchor_y, double size_pt) {
    if (visible == 0u) {
        pthread_mutex_lock(&g_cam_mu);
        g_cam_want_visible = false;
        ++g_cam_gen;
        pthread_mutex_unlock(&g_cam_mu);
        if (NSApp) dispatch_async(dispatch_get_main_queue(), ^{ hex_cam_teardown_main(); });
        dispatch_async(hex_cam_session_queue(), ^{ hex_cam_stop_session_locked_q(); });
        return 1u;
    }
    if (!NSApp || !hex_cam_has_usage_description()) return 0u;
    AVAuthorizationStatus st = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
    if (st == AVAuthorizationStatusNotDetermined) {
        bool expected = false;
        if (atomic_compare_exchange_strong(&g_cam_auth_requested, &expected, true)) {
            [AVCaptureDevice requestAccessForMediaType:AVMediaTypeVideo completionHandler:^(BOOL granted) {
                (void)granted;
                hex_mac_wake_ui();
            }];
        }
        return 0u;
    }
    if (st != AVAuthorizationStatusAuthorized) return 0u;
    pthread_mutex_lock(&g_cam_mu);
    if (!g_cam_want_visible) { g_cam_want_visible = true; ++g_cam_gen; }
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
