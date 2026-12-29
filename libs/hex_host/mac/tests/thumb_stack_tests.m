#import <assert.h>
#import <stdint.h>
#import <stdio.h>
#import <string.h>

static uint64_t g_wake_count = 0;
void hex_mac_wake_ui(void) { g_wake_count++; }

#define HEX_THUMB_TEST 1
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnullability-completeness"
#import "thumb_stack_mac.m"
#pragma clang diagnostic pop

static int g_confirm_calls = 0;
static BOOL g_confirm_answer = NO;
static NSString *g_confirm_last_path = nil;
static BOOL g_clear_during_confirm = NO;

static BOOL fake_confirm(NSString *path) {
    g_confirm_calls++;
    g_confirm_last_path = [path copy];
    if (g_clear_during_confirm) {
        os_unfair_lock_lock(&gLock);
        uint64_t cseq = ++gSeq;
        gClearSeq = cseq;
        os_unfair_lock_unlock(&gLock);
        [[ThumbStackManager shared] clearUpTo:cseq];
    }
    return g_confirm_answer;
}

static void drain_main_queue(void) {
    for (int i = 0; i < 8; i++) {
        CFRunLoopRunResult r = CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, true);
        if (r == kCFRunLoopRunTimedOut || r == kCFRunLoopRunFinished) break;
    }
}

static void reset_stack(void) {
    ThumbStackManager *mgr = [ThumbStackManager shared];
    os_unfair_lock_lock(&gLock);
    gHead = gTail = gCount = 0;
    uint64_t cseq = ++gSeq;
    gClearSeq = cseq;
    os_unfair_lock_unlock(&gLock);
    [mgr clearUpTo:cseq];
    mgr.confirmingDelete = NO;
    atomic_store_explicit(&gThumbAutoClose, false, memory_order_release);
    atomic_store_explicit(&gThumbConfirmDelete, false, memory_order_release);
    g_confirm_calls = 0;
    g_confirm_answer = NO;
    g_confirm_last_path = nil;
    g_clear_during_confirm = NO;
    gThumbConfirmHook = fake_confirm;
    g_wake_count = 0;
}

// Inserts a headless card directly (no NSPanel, no orderFrontRegardless, no focus steal).
static ThumbCardView *add_headless_card(NSString *path, uint64_t kind) {
    ThumbStackManager *mgr = [ThumbStackManager shared];
    os_unfair_lock_lock(&gLock);
    uint64_t tok = ++gSeq;
    os_unfair_lock_unlock(&gLock);
    ThumbCardView *c = [[ThumbCardView alloc] initWithPath:path kind:kind snapshot:NO];
    c.token = tok;
    __weak ThumbStackManager *wm = mgr;
    c.onAction = ^(ThumbCardView *card, uint64_t a) { [wm handleAction:a card:card]; };
    c.onDismiss = ^(ThumbCardView *card) { [wm dismissCard:card animated:NO]; };
    [mgr.cards insertObject:c atIndex:0];
    return c;
}

static uint64_t poll_one(char *out, size_t cap) {
    uint64_t act = 0;
    uint64_t n = hex_mac_thumb_poll(&act, 1, (uint8_t *)out, cap - 1);
    out[n] = '\0';
    return act;
}

static void test_alert_copy_and_buttons(void) {
    @autoreleasepool {
        NSAlert *alert = makeDeleteConfirmAlert(@"/tmp/captures/Hex Screenshot.png");
        assert(alert.alertStyle == NSAlertStyleWarning);
        assert([alert.messageText isEqualToString:@"Move this file to Trash?"]);
        assert([alert.informativeText isEqualToString:@"Hex Screenshot.png"]);
        assert(alert.buttons.count == 2);
        NSButton *trash = alert.buttons[0];
        NSButton *cancel = alert.buttons[1];
        assert([trash.title isEqualToString:@"Move to Trash"]);
        assert(trash.hasDestructiveAction == YES);
        assert([trash.keyEquivalent isEqualToString:@""]);
        assert([cancel.title isEqualToString:@"Cancel"]);
        assert([cancel.keyEquivalent isEqualToString:@"\033"]);
        assert(alert.window.initialFirstResponder == cancel);
    }
}

static void test_direct_delete_waits_for_resolve_and_restores_on_failure(void) {
    @autoreleasepool {
        reset_stack();
        ThumbStackManager *mgr = [ThumbStackManager shared];
        assert(hex_mac_thumb_set_auto_close(1) == 1);
        assert(hex_mac_thumb_set_confirm_delete(0) == 1);

        ThumbCardView *older = add_headless_card(@"/tmp/captures/older.png", 0);
        ThumbCardView *newer = add_headless_card(@"/tmp/captures/newer.png", 0);
        assert(mgr.cards.count == 2 && mgr.cards[0] == newer && mgr.cards[1] == older);
        assert(older.idleTimer != nil && newer.idleTimer != nil);
        assert([older.btnTrash.toolTip isEqualToString:@"Move to Trash"]);

        // Trash the older card (index 1): stays in place, pauses idle timer, ignores duplicates & dismiss.
        [older trashClicked:nil];
        assert(mgr.cards.count == 2 && mgr.cards[1] == older);
        assert(older.deletePending == YES);
        assert(older.idleTimer == nil);
        assert(older.btnTrash.enabled == NO && older.btnDismiss.enabled == NO);
        assert(g_confirm_calls == 0);

        [older trashClicked:nil];
        [older dismissClicked:nil];
        assert(mgr.cards.count == 2 && mgr.cards[1] == older);

        char buf[256];
        assert(poll_one(buf, sizeof(buf)) == 4 && strcmp(buf, "/tmp/captures/older.png") == 0);
        assert(poll_one(buf, sizeof(buf)) == 0);

        // Unrelated path does not resolve older.
        [mgr resolveDeleteForPath:@"/tmp/captures/newer.png" deleted:YES];
        assert(mgr.cards.count == 2 && older.deletePending == YES);

        // Failure keeps card at index 1, clears pending, and resumes idle timer.
        [mgr resolveDeleteForPath:@"/tmp/captures/older.png" deleted:NO];
        assert(mgr.cards.count == 2 && mgr.cards[1] == older);
        assert(older.deletePending == NO);
        assert(older.btnTrash.enabled == YES && older.btnDismiss.enabled == YES);
        assert(older.idleTimer != nil);

        // Retry and succeed: card is dismissed, sibling remains.
        [older trashClicked:nil];
        assert(poll_one(buf, sizeof(buf)) == 4);
        [mgr resolveDeleteForPath:@"/tmp/captures/older.png" deleted:YES];
        assert(mgr.cards.count == 1 && mgr.cards[0] == newer);
    }
}

static void test_confirm_delete_cancel_and_accept(void) {
    @autoreleasepool {
        reset_stack();
        ThumbStackManager *mgr = [ThumbStackManager shared];
        assert(hex_mac_thumb_set_auto_close(1) == 1);
        ThumbCardView *older = add_headless_card(@"/tmp/captures/a.hexannotation", 2);
        ThumbCardView *newer = add_headless_card(@"/tmp/captures/b.png", 0);

        assert(hex_mac_thumb_set_confirm_delete(1) == 1);
        [mgr syncConfirmDelete];
        assert([older.btnTrash.toolTip isEqualToString:@"Move to Trash…"]);
        assert([[older.btnTrash accessibilityLabel] isEqualToString:@"Move to Trash…"]);
        NSMenu *menu = [older buildMenuFull:YES];
        assert([menu.itemArray.lastObject.title isEqualToString:@"Move to Trash…"]);
        assert(menu.itemArray.lastObject.enabled == YES);

        // Cancel keeps card at original index 1, does not enqueue, preserves kind=2, resumes timer.
        g_confirm_answer = NO;
        [older trashClicked:nil];
        assert(older.deletePending == YES && mgr.confirmingDelete == YES);
        assert(older.idleTimer == nil);
        // Second click on another card is blocked while confirmation is pending.
        [newer trashClicked:nil];
        assert(newer.deletePending == NO);
        // Context menu disables Dismiss and Trash while pending.
        NSMenu *pendingMenu = [older buildMenuFull:YES];
        assert(pendingMenu.itemArray.lastObject.enabled == NO);

        drain_main_queue();
        assert(g_confirm_calls == 1);
        assert([g_confirm_last_path isEqualToString:@"/tmp/captures/a.hexannotation"]);
        assert(mgr.confirmingDelete == NO && older.deletePending == NO);
        assert(mgr.cards.count == 2 && mgr.cards[1] == older && older.kind == 2);
        assert(older.idleTimer != nil);
        char buf[256];
        assert(poll_one(buf, sizeof(buf)) == 0);

        // Confirm enqueues action 4 while keeping card pending until resolveDelete.
        g_confirm_answer = YES;
        [older trashClicked:nil];
        drain_main_queue();
        assert(g_confirm_calls == 2);
        assert(mgr.confirmingDelete == NO && older.deletePending == YES);
        assert(mgr.cards.count == 2 && mgr.cards[1] == older);
        assert(poll_one(buf, sizeof(buf)) == 4 && strcmp(buf, "/tmp/captures/a.hexannotation") == 0);
        [mgr resolveDeleteForPath:@"/tmp/captures/a.hexannotation" deleted:YES];
        assert(mgr.cards.count == 1 && mgr.cards[0] == newer);
    }
}

static void test_clear_during_confirm_does_not_enqueue(void) {
    @autoreleasepool {
        reset_stack();
        assert(hex_mac_thumb_set_confirm_delete(1) == 1);
        ThumbCardView *c = add_headless_card(@"/tmp/captures/gone.png", 0);
        g_confirm_answer = YES;
        g_clear_during_confirm = YES;
        [c trashClicked:nil];
        drain_main_queue();
        assert(g_confirm_calls == 1);
        assert([ThumbStackManager shared].confirmingDelete == NO);
        assert([ThumbStackManager shared].cards.count == 0);
        char buf[256];
        assert(poll_one(buf, sizeof(buf)) == 0);
    }
}

static void test_abi_guards_without_nsapp(void) {
    @autoreleasepool {
        const uint8_t nul[3] = { 'a', 0, 'b' };
        const uint8_t bad[2] = { 0xFF, 0xFE };
        assert(hex_mac_thumb_resolve_delete(NULL, 0, 1) == 0);
        assert(hex_mac_thumb_resolve_delete((const uint8_t *)"", 0, 1) == 0);
        assert(hex_mac_thumb_resolve_delete(nul, 3, 1) == 0);
        assert(hex_mac_thumb_resolve_delete(bad, 2, 1) == 0);
        assert(hex_mac_thumb_resolve_delete((const uint8_t *)"/tmp/a.png", 10, 1) == 0);
        assert(hex_mac_thumb_set_confirm_delete(1) == 1);
        assert(hex_mac_thumb_set_confirm_delete(0) == 1);
        // Without a test hook and without NSApp, confirmThumbDelete fails closed (never blocks).
        gThumbConfirmHook = NULL;
        assert(confirmThumbDelete(@"/tmp/a.png") == NO);
    }
}

int main(void) {
    test_abi_guards_without_nsapp();
    test_alert_copy_and_buttons();
    test_direct_delete_waits_for_resolve_and_restores_on_failure();
    test_confirm_delete_cancel_and_accept();
    test_clear_during_confirm_does_not_enqueue();
    reset_stack();
    printf("thumb_stack_tests: ok\n");
    return 0;
}
