#import <assert.h>
#import <stdint.h>
#import <stdio.h>

static uint64_t g_wake_count = 0;
void hex_mac_wake_ui(void) { g_wake_count++; }

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnullability-completeness"
#import "thumb_stack_mac.m"
#pragma clang diagnostic pop

static void test_pick_screen_index(void) {
    const NSUInteger nf = (NSUInteger)NSNotFound;
    assert(thumbPickScreenIndex(NULL, 0, 1, NO, NSZeroPoint, 0) == nf);

    ThumbScreenInfo screens[3] = {
        { 10u, NSMakeRect(0, 0, 1440, 900), NSMakeRect(0, 70, 1440, 805) },
        { 20u, NSMakeRect(1440, 0, 1920, 1080), NSMakeRect(1440, 0, 1920, 1055) },
        { 30u, NSMakeRect(-1920, -100, 1920, 1080), NSMakeRect(-1920, -100, 1920, 1055) },
    };
    assert(thumbPickScreenIndex(screens, 0, 10u, NO, NSZeroPoint, 0) == nf);

    // Exact display ID match wins regardless of pointer or mainScreen.
    assert(thumbPickScreenIndex(screens, 3, 10u, YES, NSMakePoint(1600, 200), 1) == 0);
    assert(thumbPickScreenIndex(screens, 3, 20u, YES, NSMakePoint(100, 100), 0) == 1);
    assert(thumbPickScreenIndex(screens, 3, 30u, YES, NSMakePoint(100, 100), 0) == 2);

    // Disconnected display ID falls back to mainScreen, then firstObject.
    assert(thumbPickScreenIndex(screens, 3, 999u, YES, NSMakePoint(-500, 200), 1) == 1);
    assert(thumbPickScreenIndex(screens, 3, 999u, YES, NSMakePoint(-500, 200), nf) == 0);

    // targetDid == 0 prefers the screen under the pointer, then mainScreen, then firstObject.
    assert(thumbPickScreenIndex(screens, 3, 0u, YES, NSMakePoint(1500, 500), 0) == 1);
    assert(thumbPickScreenIndex(screens, 3, 0u, YES, NSMakePoint(-100, 0), 0) == 2);
    assert(thumbPickScreenIndex(screens, 3, 0u, YES, NSMakePoint(9000, 9000), 1) == 1);
    assert(thumbPickScreenIndex(screens, 3, 0u, NO, NSMakePoint(1500, 500), 2) == 2);
    assert(thumbPickScreenIndex(screens, 3, 0u, NO, NSMakePoint(1500, 500), nf) == 0);
}

static void test_frame_for_index_multidisplay(void) {
    // Secondary display to the right with a Dock inset at the bottom.
    NSRect vf = NSMakeRect(1440, 50, 1920, 1030);
    const CGFloat step = kCardH + kGap; // 156

    // 0 = TopLeft
    assert(NSEqualRects(thumbFrameForIndex(vf, 0, 0), NSMakeRect(1464, 912, kCardW, kCardH)));
    assert(NSEqualRects(thumbFrameForIndex(vf, 0, 1), NSMakeRect(1464, 912 - step, kCardW, kCardH)));
    // 1 = TopRight
    assert(NSEqualRects(thumbFrameForIndex(vf, 1, 0), NSMakeRect(3132, 912, kCardW, kCardH)));
    // 2 = BottomLeft
    assert(NSEqualRects(thumbFrameForIndex(vf, 2, 0), NSMakeRect(1464, 74, kCardW, kCardH)));
    assert(NSEqualRects(thumbFrameForIndex(vf, 2, 2), NSMakeRect(1464, 74 + 2 * step, kCardW, kCardH)));
    // 3 = BottomRight
    assert(NSEqualRects(thumbFrameForIndex(vf, 3, 0), NSMakeRect(3132, 74, kCardW, kCardH)));

    // Secondary display with negative origin (left of and slightly below primary).
    NSRect neg = NSMakeRect(-1920, -100, 1920, 1055);
    assert(NSEqualRects(thumbFrameForIndex(neg, 2, 0), NSMakeRect(-1896, -76, kCardW, kCardH)));
    assert(NSEqualRects(thumbFrameForIndex(neg, 3, 0), NSMakeRect(-228, -76, kCardW, kCardH)));
    assert(NSEqualRects(thumbFrameForIndex(neg, 0, 0), NSMakeRect(-1896, 787, kCardW, kCardH)));

    // Fractional visibleFrame coordinates round to whole points.
    NSRect frac = NSMakeRect(100.4, 20.6, 800, 600);
    assert(NSEqualRects(thumbFrameForIndex(frac, 2, 0), NSMakeRect(124, 45, kCardW, kCardH)));
}

static void test_max_fit_for_height(void) {
    assert(thumbMaxFitForHeight(0.0) == 1);
    assert(thumbMaxFitForHeight(100.0) == 1);
    assert(thumbMaxFitForHeight(2.0 * kInset + kCardH) == 1);
    assert(thumbMaxFitForHeight(2.0 * kInset + 2.0 * kCardH + kGap - 1.0) == 1);
    assert(thumbMaxFitForHeight(2.0 * kInset + 2.0 * kCardH + kGap) == 2);
    assert(thumbMaxFitForHeight(2.0 * kInset + 3.0 * kCardH + 2.0 * kGap) == 3);
    assert(thumbMaxFitForHeight(4000.0) == kMaxCardsCap);
}

static void test_set_display_and_notification_headless(void) {
    @autoreleasepool {
        assert(NSApp == nil);
        assert(hex_mac_thumb_set_display(42u) == 1u);
        assert(atomic_load_explicit(&gThumbTargetDid, memory_order_acquire) == 42u);

        ThumbStackManager *mgr = [[ThumbStackManager alloc] init];
        assert(mgr.displayID == 42u);

        [mgr setTargetDisplay:77u];
        assert(mgr.displayID == 77u);

        // Posting a screen-parameter change with no cards is a safe no-op and opens no windows.
        [[NSNotificationCenter defaultCenter]
            postNotificationName:NSApplicationDidChangeScreenParametersNotification
                          object:nil];
        assert(mgr.cards.count == 0);

        assert(hex_mac_thumb_set_display(0u) == 1u);
        assert(atomic_load_explicit(&gThumbTargetDid, memory_order_acquire) == 0u);
    }
    // Verify dealloc unregistered the observer without dangling delivery.
    [[NSNotificationCenter defaultCenter]
        postNotificationName:NSApplicationDidChangeScreenParametersNotification
                      object:nil];
}

int main(void) {
    @autoreleasepool {
        test_pick_screen_index();
        test_frame_for_index_multidisplay();
        test_max_fit_for_height();
        test_set_display_and_notification_headless();
        printf("thumb_display_tests: ok\n");
    }
    return 0;
}
