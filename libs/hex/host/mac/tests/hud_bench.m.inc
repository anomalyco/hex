// Compiled into a disposable copy of hud_glass_mac.m (or paste_mac.m on older revisions).
// Observe actual GPU timestamps; pkg/ui returns encode/submit time and waits for completion on headless surfaces.
#import <Metal/Metal.h>

#import <objc/runtime.h>
#include <stdatomic.h>
#include <stdio.h>
static NSWindow *hud_window(void);
static bool glass_attached(void);
static uint64_t glass_ns, hover_ns;
static void end_glass(uint64_t *t) { glass_ns += hex_mac_now_ns() - *t; }
static void end_hover(uint64_t *t) { hover_ns += hex_mac_now_ns() - *t; }
static uint64_t submit;
static id<MTLCommandBuffer> frame;
static void (*orig_commit)(id, SEL);
static void observe_commit(id obj, SEL sel) {
    orig_commit(obj, sel);
    if ([NSThread isMainThread]) {
        submit = hex_mac_now_ns();
        frame = obj;
    }
}
@interface BenchApp : NSApplication
@end
@implementation BenchApp
- (BOOL)setActivationPolicy:(NSApplicationActivationPolicy)policy {
    (void)policy;
    return [super setActivationPolicy:NSApplicationActivationPolicyProhibited];
}
@end
static id (*nextFn)(id, SEL);
static void (*waitFn)(id, SEL);
static _Thread_local uint64_t nextNS, waitNS, flushNS;
static void (*flushFn)(id, SEL);
static void timedFlush(id o, SEL s) {
    uint64_t t = hex_mac_now_ns();
    flushFn(o, s);
    flushNS += hex_mac_now_ns() - t;
}
static id timedNext(id o, SEL s) {
    uint64_t t = hex_mac_now_ns();
    id result = nextFn(o, s);
    nextNS = hex_mac_now_ns() - t;
    return result;
}
static void timedWait(id o, SEL s) {
    uint64_t t = hex_mac_now_ns();
    waitFn(o, s);
    waitNS = hex_mac_now_ns() - t;
}
uint64_t hex_mac_bench(uint64_t op, uint64_t i, uint64_t a, uint64_t b, uint64_t c) {
    static NSPanel *panel;
    static int mode;
    static uint64_t pre;
    if (op == 3) {
        [BenchApp sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        if (!nextFn) {
            id<MTLCommandQueue> q = [MTLCreateSystemDefaultDevice() newCommandQueue];
            Class cls = object_getClass([q commandBuffer]);
            orig_commit = (void *)method_setImplementation(class_getInstanceMethod(cls, @selector(commit)),
                                                           (IMP)observe_commit);
            waitFn = (void *)method_setImplementation(
                class_getInstanceMethod(cls, @selector(waitUntilScheduled)), (IMP)timedWait);
            flushFn = (void *)method_setImplementation(
                class_getClassMethod([CATransaction class], @selector(flush)), (IMP)timedFlush);
            nextFn = (void *)method_setImplementation(
                class_getInstanceMethod([CAMetalLayer class], @selector(nextDrawable)), (IMP)timedNext);
        }
    } else if (op == 4) {
        pre = hex_mac_now_ns();
        if (hud_window().visible || !hud_window() ||
            NSApp.activationPolicy != NSApplicationActivationPolicyProhibited)
            abort();
        glass_ns = hover_ns = nextNS = waitNS = flushNS = 0;
    } else if (op == 5) {
        uint64_t done = hex_mac_now_ns();
        if (!frame || submit < c || hud_window().visible)
            abort();
        printf("R %llu %.2f %.2f %.2f %.2f %.2f %.2f %.2f %.2f %.2f %.2f\n", i, (a - pre) / 1e3,
               (done - a) / 1e3, (b - a) / 1e3, (c - b) / 1e3, glass_ns / 1e3, (submit - c) / 1e3,
               nextNS / 1e3, waitNS / 1e3, (done - submit - waitNS) / 1e3, flushNS / 1e3);
        frame = nil;
    } else if (op == 0) {
        mode = (int)i;
        if (!panel) {
            panel = [[NSPanel alloc]
                initWithContentRect:NSMakeRect(0, 0, 1200, 216)
                          styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                            backing:NSBackingStoreBuffered
                              defer:NO];
            panel.title = @"Blood Hex HUD";
            panel.contentView.wantsLayer = YES;
            [panel.contentView addSubview:[[NSView alloc] initWithFrame:panel.contentView.bounds]];
            if (hud_window() != panel || panel.visible)
                abort();
        }
        [panel setContentSize:mode ? NSMakeSize(1200, 216) : NSMakeSize(520, 120)];
        [CATransaction flush];
    } else if (op == 1) {
        uint64_t done = hex_mac_now_ns();
        if (!frame || submit < c || panel.visible)
            abort();
        double gpu = (frame.GPUEndTime - frame.GPUStartTime) * 1e6;
        if (!(gpu > 0))
            abort();
        [CATransaction flush];
        uint64_t tx = hex_mac_now_ns() - done;
        if (i % 216 == 40 && !glass_attached())
            abort();
        printf("F %d %llu %.3f %.3f %.3f %.3f %.3f %.3f %.3f %.3f %.3f\n", mode, i, (submit - a) / 1e3, gpu,
               (done - a) / 1e3, glass_ns / 1e3, tx / 1e3, (b - a) / 1e3, (c - b) / 1e3, (submit - c) / 1e3,
               hover_ns / 1e3);
        glass_ns = hover_ns = 0;
        frame = nil;
    } else if (op == 2) {
        for (int n = 0; n < 300; n++)
            @autoreleasepool {
                __block atomic_ullong start = 0;
                __block atomic_bool ready = false;
                dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 120000 + (n * 34171) % 3200000),
                               dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
                                 atomic_store(&start, hex_mac_now_ns());
                                 atomic_store_explicit(&ready, true, memory_order_release);
                                 hex_mac_wake_ui();
                               });
                do {
                    NSEvent *e = [NSApp nextEventMatchingMask:NSEventMaskAny
                                                    untilDate:[NSDate dateWithTimeIntervalSinceNow:.004]
                                                       inMode:NSDefaultRunLoopMode
                                                      dequeue:YES];
                    while (e) {
                        if (e.type != NSEventTypeApplicationDefined)
                            [NSApp sendEvent:e];
                        e = [NSApp nextEventMatchingMask:NSEventMaskAny
                                               untilDate:NSDate.distantPast
                                                  inMode:NSDefaultRunLoopMode
                                                 dequeue:YES];
                    }
                    [NSApp updateWindows];
                } while (!atomic_load_explicit(&ready, memory_order_acquire));
                uint64_t t = hex_mac_now_ns();
                hex_mac_hotkey_secure_input_active();
                uint64_t t1 = hex_mac_now_ns();
                // Control-socket polling now lives in pure-Blood hex.net.Ctl; keep the 4-column W row.
                uint64_t t2 = t1;
                hex_mac_audio_route_gen();
                uint64_t t3 = hex_mac_now_ns();
                printf("W %.3f %.3f %.3f %.3f\n", (t - atomic_load(&start)) / 1e3, (t1 - t) / 1e3,
                       (t2 - t1) / 1e3, (t3 - t2) / 1e3);
            }
    }
    return 0;
}
