#import <assert.h>
#import <stdint.h>
#import <stdio.h>
#import <string.h>

static uint64_t g_fake_now_ns = 1000000000ULL;
uint64_t hex_mac_now_ns(void) { return g_fake_now_ns; }

#import "slack_speakers_mac.m"

static void test_sanitize_field(void) {
    assert([ss_sanitize_field(nil, 64) isEqualToString:@""]);
    assert([ss_sanitize_field(@"", 64) isEqualToString:@""]);
    assert([ss_sanitize_field(@"Alice\tBob\r\n\x1f\x7f", 64) isEqualToString:@"Alice Bob    "]);
    assert([ss_sanitize_field(@"abcdef", 4) isEqualToString:@"abcd"]);
    // High surrogate at truncation boundary must be dropped so UTF-16 stays valid.
    NSString *emoji = @"ab\U0001F600cd"; // 2 + 2 + 2 UTF-16 units
    assert([ss_sanitize_field(emoji, 3) isEqualToString:@"ab"]);
    assert([ss_sanitize_field(emoji, 4) isEqualToString:@"ab\U0001F600"]);
}

static void test_roles_and_classes(void) {
    assert(ss_is_shell_role(@"AXApplication"));
    assert(ss_is_shell_role(@"AXMenuBar"));
    assert(!ss_is_shell_role(@"AXWindow"));
    assert(!ss_is_shell_role(@"AXCell"));
    assert(!ss_is_shell_role(nil));

    NSArray *classes = @[@"c-base", @"p-huddle_peer_tile", @42];
    assert(ss_cf_has_class((__bridge CFTypeRef)classes, @"p-huddle_peer_tile"));
    assert(!ss_cf_has_class((__bridge CFTypeRef)classes, @"p-huddle_peer_tile__overlay--active_speaker"));
    assert(!ss_cf_has_class((__bridge CFTypeRef)@"p-huddle_peer_tile", @"p-huddle_peer_tile"));
    assert(!ss_cf_has_class(NULL, @"p-huddle_peer_tile"));

    assert(ss_is_tile(@"AXCell", (__bridge CFTypeRef)classes));
    assert(!ss_is_tile(@"AXGroup", (__bridge CFTypeRef)classes));
    assert(!ss_is_tile(@"AXCell", (__bridge CFTypeRef)@[@"other"]));
}

static void test_tile_line_formatting(void) {
    NSMutableString *out = [NSMutableString string];
    ss_append_tile_line(
        out, 1u, true,
        @"huddle-grid-gridcell-c1_U123",
        @[@"•", @"Mira\tOkonkwo"],
        @"View Mira's profile",
        @"desc\nline"
    );
    NSString *expected = @"T\t1\t1\thuddle-grid-gridcell-c1_U123\t•\x1fMira Okonkwo\tView Mira's profile\tdesc line\n";
    assert([out isEqualToString:expected]);
}

static void test_ring_fifo_overflow_and_gen(void) {
    pthread_mutex_lock(&g_ss_mu);
    ss_ring_clear_locked();
    uint64_t gen = atomic_fetch_add_explicit(&g_ss_gen, 1u, memory_order_acq_rel) + 1u;
    atomic_store_explicit(&g_ss_running, true, memory_order_release);
    pthread_mutex_unlock(&g_ss_mu);

    // Stale generation is ignored.
    const char *stale = "S\t1\t0\tok\n";
    ss_ring_push(gen - 1u, (const uint8_t *)stale, strlen(stale));
    uint8_t buf[256];
    assert(hex_mac_slack_speakers_poll(buf, sizeof(buf)) == 0u);

    // Push more than SLACK_RING_CAP; oldest entries are dropped in FIFO order.
    for (uint32_t i = 0; i < SLACK_RING_CAP + 3u; i++) {
        char msg[64];
        int len = snprintf(msg, sizeof(msg), "S\t%u\t1\tok\n", i);
        ss_ring_push(gen, (const uint8_t *)msg, (uint64_t)len);
    }
    for (uint32_t i = 3u; i < SLACK_RING_CAP + 3u; i++) {
        char expected[64];
        int elen = snprintf(expected, sizeof(expected), "S\t%u\t1\tok\n", i);
        uint64_t got = hex_mac_slack_speakers_poll(buf, sizeof(buf));
        assert(got == (uint64_t)elen);
        assert(memcmp(buf, expected, (size_t)elen) == 0);
    }
    assert(hex_mac_slack_speakers_poll(buf, sizeof(buf)) == 0u);

    // Oversized snapshot degrades to cut_short instead of truncating a tile line.
    NSMutableString *huge = [NSMutableString string];
    for (int i = 0; i < 2000; i++) [huge appendString:@"0123456789"];
    ss_publish_snapshot(gen, 5000ULL, 12ULL, @"ok", huge);
    uint64_t got = hex_mac_slack_speakers_poll(buf, sizeof(buf));
    const char *cut = "S\t5000\t12\tcut_short\n";
    assert(got == strlen(cut) && memcmp(buf, cut, strlen(cut)) == 0);

    // Stop clears buffered snapshots and bumps generation.
    ss_publish_snapshot(gen, 6000ULL, 1ULL, @"no_windows", @"");
    (void)hex_mac_slack_speakers_stop();
    assert(hex_mac_slack_speakers_poll(buf, sizeof(buf)) == 0u);
    dispatch_sync(slack_speakers_queue(), ^{});
}

int main(void) {
    @autoreleasepool {
        test_sanitize_field();
        test_roles_and_classes();
        test_tile_line_formatting();
        test_ring_fifo_overflow_and_gen();
    }
    printf("ok: slack_speakers_tests (4/4)\n");
    return 0;
}
