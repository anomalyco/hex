#import <assert.h>
#import <stdio.h>
#import <string.h>

void hex_mac_wake_ui(void) {}

#import "ax_mac.m"

static void test_sanitize_http_url(void) {
    assert([sanitize_http_url(@"HTTPS://user:pass@Docs.Example.COM:8443/a/b?token=secret#frag", 1024)
            isEqualToString:@"https://docs.example.com:8443/a/b"]);
    assert([sanitize_http_url(@"http://localhost:3000/page?x=1", 1024)
            isEqualToString:@"http://localhost:3000/page"]);
    assert(sanitize_http_url(@"file:///etc/passwd", 1024) == nil);
    assert(sanitize_http_url(@"javascript:alert(1)", 1024) == nil);
    assert(sanitize_http_url(@"data:text/html,hi", 1024) == nil);
    assert(sanitize_http_url(@"https://example.com/\r\n", 1024) == nil);
    assert(sanitize_http_url(@"https://", 1024) == nil);
    assert(sanitize_http_url(@"", 1024) == nil);
    NSMutableString *longPath = [NSMutableString stringWithString:@"https://example.com/"];
    for (int i = 0; i < 1200; i++) [longPath appendString:@"x"];
    assert([sanitize_http_url(longPath, 1024) isEqualToString:@"https://example.com"]);
    NSMutableString *huge = [NSMutableString stringWithString:@"https://example.com/"];
    for (int i = 0; i < 4100; i++) [huge appendString:@"x"];
    assert(sanitize_http_url(huge, 1024) == nil);
    assert(sanitize_http_url(@"https://example.com/ok", 8) == nil);
}

static void test_walk_iframe_and_truncation(void) {
    NSString *found = nil;
    BOOL top = NO;
    ax_url_walk_visit(&found, &top, @"AXWebArea", @"https://inner.example/frame", 1024);
    ax_url_walk_visit(&found, &top, @"AXWebArea", @"https://outer.example/top?k=1", 1024);
    ax_url_walk_visit(&found, &top, @"AXWindow", nil, 1024);
    assert([ax_url_walk_finish(found, top, NO) isEqualToString:@"https://outer.example/top"]);

    found = nil; top = NO;
    ax_url_walk_visit(&found, &top, @"AXWebArea", @"https://inner.example/frame", 1024);
    ax_url_walk_visit(&found, &top, @"AXWebArea", @"data:text/html,evil", 1024);
    ax_url_walk_visit(&found, &top, @"AXWindow", nil, 1024);
    assert(ax_url_walk_finish(found, top, NO) == nil);

    found = nil; top = NO;
    ax_url_walk_visit(&found, &top, @"AXWebArea", @"https://inner.example/frame", 1024);
    ax_url_walk_visit(&found, &top, @"AXWebArea", nil, 1024);
    ax_url_walk_visit(&found, &top, @"AXApplication", nil, 1024);
    assert(ax_url_walk_finish(found, top, NO) == nil);

    found = nil; top = NO;
    ax_url_walk_visit(&found, &top, @"AXWebArea", @"https://inner.example/frame", 1024);
    assert(!top && ax_url_walk_finish(found, top, NO) == nil);

    found = nil; top = NO;
    ax_url_walk_visit(&found, &top, @"AXWebArea", @"https://inner.example/frame", 1024);
    assert(ax_url_walk_finish(found, YES, YES) == nil);
    assert(ax_url_walk_finish(found, NO, YES) == nil);
}

static void test_url_slot_ring_and_zero_mask(void) {
    uint8_t out[1024];
    const bool secure = IsSecureEventInputEnabled();
    assert(hex_mac_ax_url_read(0, out, sizeof(out)) == 0);
    assert(hex_mac_ax_url_read(999, out, sizeof(out)) == 0);

    pthread_mutex_lock(&g_ax_url_mu);
    HexAxUrlSlot *s = &g_ax_url_slots[3];
    s->token = 3; s->len = 0; s->ready = false;
    pthread_mutex_unlock(&g_ax_url_mu);
    if (secure) {
        assert(hex_mac_ax_url_read(3, out, sizeof(out)) == 0);
    } else {
        assert(hex_mac_ax_url_read(3, out, sizeof(out)) == UINT64_MAX);
    }

    const char *u = "https://docs.example.com/a";
    pthread_mutex_lock(&g_ax_url_mu);
    s->token = 3;
    memcpy(s->buf, u, strlen(u));
    s->len = strlen(u);
    s->ready = true;
    pthread_mutex_unlock(&g_ax_url_mu);
    assert(hex_mac_ax_url_read(3, out, 8) == 0);
    uint64_t n = hex_mac_ax_url_read(3, out, sizeof(out));
    if (secure) {
        assert(n == 0);
    } else {
        assert(n == strlen(u) && memcmp(out, u, n) == 0);
    }

    pthread_mutex_lock(&g_ax_url_mu);
    s->token = 3 + HEX_AX_URL_SLOTS; s->len = 0; s->ready = true;
    pthread_mutex_unlock(&g_ax_url_mu);
    assert(hex_mac_ax_url_read(3, out, sizeof(out)) == 0);

    pthread_mutex_lock(&g_ax_mu);
    g_ax_buf[0] = 'x'; g_ax_len = 1;
    g_ax_ctx_buf[0] = 'y'; g_ax_ctx_len = 1;
    pthread_mutex_unlock(&g_ax_mu);
    assert(hex_mac_ax_caret_prefetch(0) == 0);
    assert(hex_mac_ax_caret_prefix(out, sizeof(out)) == 0);
    assert(hex_mac_ax_screen_context(out, sizeof(out)) == 0);

    // Async window-title reads share the same token-scoped ring and fail-closed contract.
    assert(hex_mac_ax_title_read(0, out, sizeof(out)) == 0);
    const char *title = "Design Review";
    pthread_mutex_lock(&g_ax_url_mu);
    HexAxUrlSlot *ts = &g_ax_url_slots[4];
    ts->token = 4;
    memcpy(ts->buf, title, strlen(title));
    ts->len = strlen(title);
    ts->ready = true;
    pthread_mutex_unlock(&g_ax_url_mu);
    uint64_t tn = hex_mac_ax_title_read(4, out, sizeof(out));
    if (secure) {
        assert(tn == 0);
        printf("note: secure input active (screen locked); verified fail-closed, skipped unlocked live read\n");
    } else {
        assert(tn == strlen(title) && memcmp(out, title, tn) == 0);
    }
}

int main(void) {
    @autoreleasepool {
        test_sanitize_http_url();
        test_walk_iframe_and_truncation();
        test_url_slot_ring_and_zero_mask();
    }
    printf("ok: ax_url_tests (ASan + UBSan)\n");
    return 0;
}