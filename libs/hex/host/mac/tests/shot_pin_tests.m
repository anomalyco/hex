#import <assert.h>
#import <math.h>
#import <stdint.h>
#import <stdio.h>
#import <string.h>

static uint64_t g_wake_count = 0;
void hex_mac_wake_ui(void) { g_wake_count++; }
uint64_t hex_mac_pb_write_file(const uint8_t *path, uint64_t len) {
    (void)path;
    (void)len;
    return 0;
}
uint64_t hex_mac_reveal_path(const uint8_t *path, uint64_t len, uint64_t select_item) {
    (void)path;
    (void)len;
    (void)select_item;
    return 0;
}

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnullability-completeness"
#import "shot_pin_mac.m"
#pragma clang diagnostic pop

static BOOL near_eq(CGFloat a, CGFloat b) {
    return fabs(a - b) < 1e-6;
}

static BOOL rect_inside(NSRect r, NSRect bounds) {
    return NSMinX(r) >= NSMinX(bounds) - 1e-6
        && NSMinY(r) >= NSMinY(bounds) - 1e-6
        && NSMaxX(r) <= NSMaxX(bounds) + 1e-6
        && NSMaxY(r) <= NSMaxY(bounds) + 1e-6;
}

static void test_top_right_cascade_and_wrap(void) {
    NSRect vf = NSMakeRect(0.0, 38.0, 1440.0, 862.0);
    NSSize px = NSMakeSize(800.0, 600.0);
    NSRect first = pinComputeFrame(vf, 2.0, px, 0, NO, NSZeroRect);
    assert(near_eq(first.size.width, 400.0));
    assert(near_eq(first.size.height, 300.0));
    assert(near_eq(NSMaxX(first), NSMaxX(vf) - kPinMargin));
    assert(near_eq(NSMaxY(first), NSMaxY(vf) - kPinMargin));
    assert(rect_inside(first, vf));

    // Cascades down-left (smaller x, smaller y in AppKit bottom-left coords) for 0..5.
    NSRect prev = first;
    for (NSUInteger i = 1; i < kPinCascadeWrap; i++) {
        NSRect cur = pinComputeFrame(vf, 2.0, px, i, NO, NSZeroRect);
        assert(near_eq(cur.origin.x - prev.origin.x, -kPinStagger));
        assert(near_eq(cur.origin.y - prev.origin.y, -kPinStagger));
        assert(rect_inside(cur, vf));
        prev = cur;
    }

    // Wraps cleanly across the full max-open range (6..11).
    for (NSUInteger i = kPinCascadeWrap; i < kPinMaxOpen; i++) {
        NSRect wrapped = pinComputeFrame(vf, 2.0, px, i, NO, NSZeroRect);
        NSRect base = pinComputeFrame(vf, 2.0, px, i % kPinCascadeWrap, NO, NSZeroRect);
        assert(NSEqualRects(wrapped, base));
        assert(rect_inside(wrapped, vf));
    }
}

static void test_anchor_and_clamping(void) {
    // Custom anchor rect scales to <= 0.45 of anchor and anchors inside its top-right.
    NSRect vf = NSMakeRect(0.0, 38.0, 1440.0, 862.0);
    NSRect anchor = NSMakeRect(200.0, 100.0, 1000.0, 600.0);
    NSRect pinned = pinComputeFrame(vf, 2.0, NSMakeSize(800.0, 600.0), 0, YES, anchor);
    assert(pinned.size.width <= kPinAnchorFit * NSWidth(anchor) + 1.0);
    assert(pinned.size.height <= kPinAnchorFit * NSHeight(anchor) + 1.0);
    assert(near_eq(NSMaxX(pinned), NSMaxX(anchor) - kPinMargin));
    assert(near_eq(NSMaxY(pinned), NSMaxY(anchor) - kPinMargin));
    assert(rect_inside(pinned, vf));

    // Negative-origin secondary display with anchor overflowing top-right edge.
    NSRect negVf = NSMakeRect(-1920.0, -240.0, 1920.0, 1000.0);
    NSRect edgeAnchor = NSMakeRect(-300.0, 520.0, 400.0, 300.0);
    NSRect clamped = pinComputeFrame(negVf, 1.0, NSMakeSize(400.0, 300.0), 0, YES, edgeAnchor);
    assert(rect_inside(clamped, negVf));
    assert(near_eq(NSMaxX(clamped), NSMaxX(negVf)));
    assert(near_eq(NSMaxY(clamped), NSMaxY(negVf)));

    // Small display clamps cascade and oversized images strictly inside visibleFrame.
    NSRect smallVf = NSMakeRect(10.0, 20.0, 200.0, 150.0);
    for (NSUInteger i = 0; i < kPinMaxOpen; i++) {
        NSRect r = pinComputeFrame(smallVf, 1.0, NSMakeSize(2000.0, 1200.0), i, NO, NSZeroRect);
        assert(rect_inside(r, smallVf));
    }

    // Tiny display smaller than kPinMinW/kPinMinH never overflows visibleFrame.
    NSRect tinyVf = NSMakeRect(0.0, 0.0, 90.0, 60.0);
    NSRect tiny = pinComputeFrame(tinyVf, 2.0, NSMakeSize(400.0, 300.0), 3, NO, NSZeroRect);
    assert(rect_inside(tiny, tinyVf));
}

static void test_opacity_clamping(void) {
    assert(near_eq(pinClampOpacity(-1.0), kPinMinOpacity));
    assert(near_eq(pinClampOpacity(0.0), kPinMinOpacity));
    assert(near_eq(pinClampOpacity(0.19), kPinMinOpacity));
    assert(near_eq(pinClampOpacity(0.2), 0.2));
    assert(near_eq(pinClampOpacity(0.6), 0.6));
    assert(near_eq(pinClampOpacity(1.0), 1.0));
    assert(near_eq(pinClampOpacity(1.5), kPinMaxOpacity));
    assert(near_eq(pinClampOpacity(NAN), kPinMaxOpacity));
    assert(near_eq(pinClampOpacity(INFINITY), kPinMaxOpacity));
    assert(near_eq(pinClampOpacity(-INFINITY), kPinMaxOpacity));
}

static void test_action_ring_and_poll(void) {
    @autoreleasepool {
        assert(hex_mac_pin_close_all() == 1u);
        g_wake_count = 0;

        uint64_t act = 77u;
        uint8_t buf[256];
        assert(hex_mac_pin_poll(&act, 1, buf, sizeof(buf)) == 0u);
        assert(act == 0u);
        assert(hex_mac_pin_poll(NULL, 0, NULL, 0) == 0u);

        // Ignored invalid inputs.
        pinEnqueueAction(0u, @"/tmp/ignored.png");
        pinEnqueueAction(kPinActionEdit, @"");
        assert(g_wake_count == 0u);

        // Enqueue and drain Edit action.
        pinEnqueueAction(kPinActionEdit, @"/tmp/pinned-shot.png");
        assert(g_wake_count == 1u);
        uint64_t n = hex_mac_pin_poll(&act, 1, buf, sizeof(buf));
        assert(act == kPinActionEdit);
        assert(n == strlen("/tmp/pinned-shot.png"));
        assert(memcmp(buf, "/tmp/pinned-shot.png", (size_t)n) == 0);
        assert(hex_mac_pin_poll(&act, 1, buf, sizeof(buf)) == 0u && act == 0u);

        // Overflow drops oldest entries while preserving FIFO order for newest kPinRingN.
        for (uint32_t i = 0; i < kPinRingN + 3u; i++) {
            pinEnqueueAction(kPinActionEdit, [NSString stringWithFormat:@"/tmp/p%u.png", i]);
        }
        n = hex_mac_pin_poll(&act, 1, buf, sizeof(buf));
        assert(act == kPinActionEdit);
        assert(n == strlen("/tmp/p3.png"));
        assert(memcmp(buf, "/tmp/p3.png", (size_t)n) == 0);

        // close_all clears remaining queued actions without requiring NSApp.
        assert(hex_mac_pin_close_all() == 1u);
        assert(hex_mac_pin_poll(&act, 1, buf, sizeof(buf)) == 0u && act == 0u);

        // UTF-8 safe truncation on a tight output buffer.
        pinEnqueueAction(kPinActionEdit, @"/tmp/caf\u00e9.png");
        n = hex_mac_pin_poll(&act, 1, buf, 9u);
        assert(act == kPinActionEdit);
        assert(n == 8u);
        assert(memcmp(buf, "/tmp/caf", 8u) == 0);
    }
}

int main(void) {
    @autoreleasepool {
        test_top_right_cascade_and_wrap();
        test_anchor_and_clamping();
        test_opacity_clamping();
        test_action_ring_and_poll();
    }
    printf("shot_pin_tests: ok\n");
    return 0;
}
