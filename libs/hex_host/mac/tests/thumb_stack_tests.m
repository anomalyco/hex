// Headless macOS unit tests for Quick Access thumbnail stack delete confirmation,
// result-gated delete, geometry, drag threshold, swipe-to-dismiss state machine,
// stack-order slot mapping, tooltips, and offscreen card wiring.
// Never creates/orders live windows, wakes displays, or steals focus.
#import <assert.h>
#import <math.h>
#import <stdint.h>
#import <stdio.h>
#import <string.h>

static uint64_t g_wake_count = 0;
void hex_mac_wake_ui(void) { g_wake_count++; }

#define HEX_THUMB_TEST 1
#define HEX_PARITY_SNAPSHOT 1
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
        older.hovered = YES;
        assert(older.btnTrash.enabled == NO && older.btnDismiss.enabled == NO && older.btnCopy.enabled == YES);
        older.hovered = NO;
        assert(older.idleTimer == nil);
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
        assert(older.idleTimer != nil);
        older.hovered = YES;
        assert(older.btnTrash.enabled == YES && older.btnDismiss.enabled == YES);
        older.hovered = NO;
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

static void test_editor_open_abi_guards(void) {
    assert(NSApp == nil);
    const uint8_t nul[3] = { 'a', 0, 'b' };
    const uint8_t bad[2] = { 0xFF, 0xFE };
    const uint8_t *p = (const uint8_t *)"/tmp/captures/a.png";
    assert(hex_mac_thumb_set_editor_open(NULL, 0, 0) == 0);
    assert(hex_mac_thumb_set_editor_open(NULL, 5, 1) == 0);
    assert(hex_mac_thumb_set_editor_open(p, strlen((const char *)p), 1) == 0);
    assert(hex_mac_thumb_set_editor_open(nul, 3, 1) == 0);
    assert(hex_mac_thumb_set_editor_open((const uint8_t *)"", 0, 1) == 0);
    assert(hex_mac_thumb_set_editor_open(bad, 2, 0) == 0);
    assert(hex_mac_thumb_set_editor_open(p, kPathCap + 1, 0) == 0);
}

static void test_editor_open_pauses_auto_close(void) {
    @autoreleasepool {
        reset_stack();
        ThumbStackManager *mgr = [ThumbStackManager shared];
        assert(hex_mac_thumb_set_auto_close(1) == 1);
        ThumbCardView *a = add_headless_card(@"/tmp/captures/editor-a.png", 0);
        ThumbCardView *b = add_headless_card(@"/tmp/captures/editor-b.png", 0);
        assert(a.idleTimer != nil && b.idleTimer != nil);
        [mgr setEditorOpen:YES forPath:@"/tmp/captures/editor-a.png"];
        assert(a.editorOpen == YES && a.idleTimer == nil);
        assert(b.editorOpen == NO && b.idleTimer != nil);
        [mgr setEditorOpen:NO forPath:@"/tmp/captures/editor-a.png"];
        assert(a.editorOpen == NO && a.idleTimer != nil);
        [mgr setEditorOpen:YES forPath:@"/tmp/captures/editor-a.png"];
        [mgr setEditorOpen:YES forPath:@"/tmp/captures/editor-b.png"];
        [mgr setEditorOpen:NO forPath:@""];
        assert(!a.editorOpen && !b.editorOpen && a.idleTimer != nil && b.idleTimer != nil);

        // trimToFit skips editor-open cards and evicts an idle sibling next.
        [mgr setEditorOpen:YES forPath:@"/tmp/captures/editor-a.png"];
        [mgr.cards removeObjectIdenticalTo:a];
        [mgr.cards addObject:a];
        assert([mgr.cards lastObject] == a);
        for (NSUInteger i = 0; i < kMaxCardsCap; i++) {
            add_headless_card([NSString stringWithFormat:@"/tmp/captures/editor-c%lu.png", (unsigned long)i], 0);
        }
        [mgr trimToFit];
        assert([mgr.cards indexOfObjectIdenticalTo:a] != (NSUInteger)NSNotFound);
        assert([mgr.cards indexOfObjectIdenticalTo:b] == (NSUInteger)NSNotFound);
        reset_stack();
    }
}

static void test_keyboard_focus_pauses_auto_close(void) {
    @autoreleasepool {
        reset_stack();
        assert(hex_mac_thumb_set_auto_close(1) == 1);
        ThumbCardView *c = add_headless_card(@"/tmp/captures/focus.png", 0);
        assert(c.idleTimer != nil && c.focused == NO);
        c.focused = YES;
        assert(c.idleTimer == nil);
        c.focused = NO;
        assert(c.idleTimer != nil);
        assert([c becomeFirstResponder]);
        assert(c.focused == YES && c.idleTimer == nil);
        assert([c resignFirstResponder]);
        assert(c.focused == NO && c.idleTimer != nil);
        assert([c.btnCopy becomeFirstResponder]);
        assert(c.focused == YES && c.idleTimer == nil);
        assert([c.btnCopy resignFirstResponder]);
        assert(c.focused == NO && c.idleTimer != nil);
        reset_stack();
    }
}

@interface TestKeyPanel : NSPanel
@property (nonatomic, assign) BOOL fakeKey;
@end
@implementation TestKeyPanel
- (BOOL)isKeyWindow { return self.fakeKey; }
@end
static void test_focus_only_on_key_window_and_hover_resync(void) {
    @autoreleasepool {
        reset_stack();
        assert(hex_mac_thumb_set_auto_close(1) == 1);
        ThumbCardView *c = [[ThumbCardView alloc] initWithPath:@"/tmp/captures/focus.png" kind:0 snapshot:NO];
        NSPanel *p = makeThumbCardPanel(c);
        assert(!p.isKeyWindow && c.idleTimer != nil);
        assert([p makeFirstResponder:c] && c.focused == NO && c.idleTimer != nil);
        assert([c becomeFirstResponder] && c.focused == NO && c.idleTimer != nil);
        assert([c.btnCopy becomeFirstResponder] && c.focused == NO && c.idleTimer != nil);
        [p close];
        TestKeyPanel *kp = [[TestKeyPanel alloc] initWithContentRect:NSMakeRect(-10000, -10000, kCardW, kCardH)
            styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
        kp.contentView = c; kp.fakeKey = YES;
        assert([kp makeFirstResponder:c] && c.focused == YES && c.idleTimer == nil);
        assert([kp makeFirstResponder:c.btnCopy] && c.focused == YES && c.idleTimer == nil);
        kp.fakeKey = NO;
        [c updateIdleTimer];
        assert(c.focused == NO && c.idleTimer != nil);
        kp.fakeKey = YES;
        assert([kp makeFirstResponder:c] && c.focused == YES && c.idleTimer == nil);
        kp.fakeKey = NO;
        [[NSNotificationCenter defaultCenter] postNotificationName:NSWindowDidResignKeyNotification object:kp];
        assert(c.focused == NO && c.idleTimer != nil);
        c.hovered = YES;
        assert(c.idleTimer == nil);
        [c menuDidClose:[NSMenu new]];
        assert(c.hovered == NO && c.idleTimer != nil);
        id dummy = [NSObject new]; c.hovered = YES; c.dragStarted = YES;
        [c draggingSession:dummy endedAtPoint:NSZeroPoint operation:NSDragOperationNone];
        assert(c.hovered == NO && c.dragStarted == NO && c.idleTimer != nil);
        [c stop]; [kp close];
    }
}

static void test_temp_lease_recording_card(void) {
    @autoreleasepool {
        reset_stack();
        assert(hex_mac_thumb_set_auto_close(1) == 1);
        ThumbStackManager *mgr = [ThumbStackManager shared];
        ThumbCardView *rec = add_headless_card(@"/tmp/captures/tmp-recordings/clip.mp4", 1 | kThumbKindFlagTempLease);
        assert(rec.kind == 1 && rec.tempLease == YES);
        assert(rec.idleTimer == nil);
        assert([rec.btnDismiss.toolTip isEqualToString:@"Dismiss · Not saved"]);
        char buf[256];
        [mgr dismissPath:@"/tmp/captures/tmp-recordings/clip.mp4"];
        assert(poll_one(buf, sizeof(buf)) == kThumbActDismiss && strcmp(buf, "/tmp/captures/tmp-recordings/clip.mp4") == 0);

        // Eviction also emits kThumbActDismiss for temp-lease cards.
        ThumbCardView *oldest = add_headless_card(@"/tmp/captures/tmp-recordings/evict.mp4", 1 | kThumbKindFlagTempLease);
        add_headless_card(@"/tmp/captures/keep.png", 0);
        for (NSUInteger i = 0; i < kMaxCardsCap; i++) {
            add_headless_card([NSString stringWithFormat:@"/tmp/captures/fill%lu.png", (unsigned long)i], 0);
        }
        [mgr trimToFit];
        assert([mgr.cards indexOfObjectIdenticalTo:oldest] == (NSUInteger)NSNotFound);
        assert(poll_one(buf, sizeof(buf)) == kThumbActDismiss && strcmp(buf, "/tmp/captures/tmp-recordings/evict.mp4") == 0);
        reset_stack();
    }
}

static BOOL near(CGFloat a, CGFloat b) { return fabs(a - b) < 1e-4; }

static void test_drag_threshold(void) {
    assert(!thumbDragPastThreshold(0.0, 0.0));
    assert(!thumbDragPastThreshold(3.0, 0.0));
    assert(!thumbDragPastThreshold(0.0, -3.9));
    assert(!thumbDragPastThreshold(2.0, 3.0)); // sqrt(13) = 3.605
    assert(thumbDragPastThreshold(4.0, 0.0));
    assert(thumbDragPastThreshold(0.0, -4.0));
    assert(thumbDragPastThreshold(3.0, 3.0));  // sqrt(18) = 4.242
    assert(!thumbDragPastThreshold(NAN, 0.0));
    assert(!thumbDragPastThreshold(INFINITY, 0.0));
}

static void test_card_and_badge_layout(void) {
    ThumbCardLayout lay = thumbCardLayout(kCardW, kCardH);
    // Horizontal Copy (92x32 face, 92x44 hit) + 8 pt visible gap + Edit (32x32 face, 44x44 hit).
    assert(near(lay.copyFace.size.width, 92.0) && near(lay.copyFace.size.height, 32.0));
    assert(near(lay.copyHit.size.width, 92.0) && near(lay.copyHit.size.height, 44.0));
    assert(near(lay.editHit.size.width, 44.0) && near(lay.editHit.size.height, 44.0));
    assert(near(lay.copyFace.origin.x, 36.0) && near(lay.copyFace.origin.y, 56.0));
    CGFloat editFaceLeft = lay.editCenter.x - kEditFace * 0.5;
    CGFloat editFaceRight = lay.editCenter.x + kEditFace * 0.5;
    assert(near(editFaceLeft - CGRectGetMaxX(lay.copyFace), 8.0));
    assert(near(lay.editHit.origin.x - CGRectGetMaxX(lay.copyHit), 2.0));
    // Centered pair on 204 pt card and 4 pt vertical clearance from corner hit boxes.
    assert(near(lay.copyFace.origin.x, kCardW - editFaceRight));
    assert(near(lay.copyHit.origin.y - CGRectGetMaxY(lay.dismissHit), 4.0));
    assert(near(lay.trashHit.origin.y - CGRectGetMaxY(lay.copyHit), 4.0));
    assert(near(lay.editCenter.y, kCardH * 0.5));

    // Bottom-center 18 pt recording badge flush with 10 pt corner face inset, capped at 120 pt.
    CGRect b1 = thumbBadgeRect(kCardW, kCardH, 80.0);
    assert(near(b1.size.width, 80.0) && near(b1.size.height, 18.0));
    assert(near(b1.origin.x, 62.0) && near(CGRectGetMaxY(b1), kCardH - kCornerInset));
    CGRect b2 = thumbBadgeRect(kCardW, kCardH, 190.0);
    assert(near(b2.size.width, 120.0) && near(b2.origin.x, 42.0));
}

static void test_stack_order_and_frames(void) {
    NSRect vf = NSMakeRect(0, 0, 1280, 800);
    // 3 cards: index 0 is newest, index 2 is oldest.
    assert(thumbSlotIndex(0, 3, kThumbOrderNewestFirst) == 0);
    assert(thumbSlotIndex(1, 3, kThumbOrderNewestFirst) == 1);
    assert(thumbSlotIndex(2, 3, kThumbOrderNewestFirst) == 2);

    assert(thumbSlotIndex(0, 3, kThumbOrderOldestFirst) == 2);
    assert(thumbSlotIndex(1, 3, kThumbOrderOldestFirst) == 1);
    assert(thumbSlotIndex(2, 3, kThumbOrderOldestFirst) == 0);

    // BottomLeft (2): NewestFirst puts newest at lowest y; OldestFirst puts newest at highest y.
    NSRect bl0 = thumbFrameForSlot(vf, 2, thumbSlotIndex(0, 2, kThumbOrderNewestFirst));
    NSRect bl1 = thumbFrameForSlot(vf, 2, thumbSlotIndex(1, 2, kThumbOrderNewestFirst));
    assert(bl0.origin.y < bl1.origin.y && near(bl0.origin.x, kInset));
    NSRect blOld0 = thumbFrameForSlot(vf, 2, thumbSlotIndex(0, 2, kThumbOrderOldestFirst));
    NSRect blOld1 = thumbFrameForSlot(vf, 2, thumbSlotIndex(1, 2, kThumbOrderOldestFirst));
    assert(blOld0.origin.y > blOld1.origin.y);

    // TopRight (1): NewestFirst puts newest at highest y; OldestFirst puts newest at lowest y.
    NSRect tr0 = thumbFrameForSlot(vf, 1, thumbSlotIndex(0, 2, kThumbOrderNewestFirst));
    NSRect tr1 = thumbFrameForSlot(vf, 1, thumbSlotIndex(1, 2, kThumbOrderNewestFirst));
    assert(tr0.origin.y > tr1.origin.y && near(NSMaxX(tr0), 1280.0 - kInset));
    NSRect trOld0 = thumbFrameForSlot(vf, 1, thumbSlotIndex(0, 2, kThumbOrderOldestFirst));
    NSRect trOld1 = thumbFrameForSlot(vf, 1, thumbSlotIndex(1, 2, kThumbOrderOldestFirst));
    assert(trOld0.origin.y < trOld1.origin.y);

    // Hint frame anchors to the chosen corner with kInset.
    NSRect hf = thumbHintFrame(vf, 3, 220.0, 28.0);
    assert(near(NSMaxX(hf), 1280.0 - kInset) && near(NSMinY(hf), kInset));
}

static void test_swipe_state_machine(void) {
    assert(near(thumbSwipeSign(0), -1.0) && near(thumbSwipeSign(2), -1.0));
    assert(near(thumbSwipeSign(1), 1.0) && near(thumbSwipeSign(3), 1.0));

    // Inward rubber-band caps at 32 pt and never fades or dismisses.
    assert(near(thumbSwipeMapSigned(50.0), 50.0));
    assert(thumbSwipeMapSigned(-1000.0) >= -32.0 - 1e-4);
    assert(near(thumbSwipeMapSigned(-96.0), -32.0));
    assert(near(thumbSwipeOpacity(20.0, -1.0, kCardW), 1.0));
    assert(thumbSwipeOpacity(-100.0, -1.0, kCardW) < 1.0);
    assert(near(thumbSwipeOpacity(-1000.0, -1.0, kCardW), 1.0 - kSwipeFadeMax));

    // Vertical scroll is rejected.
    ThumbSwipeState st = {0};
    assert(thumbSwipeFeed(&st, 0.0, 10.0, -1.0, 1.0, ThumbSwipePhaseBegan, NO, kCardW) == ThumbSwipeIgnored);
    assert(st.probeRejected && !st.active);
    assert(thumbSwipeFeed(&st, -20.0, 0.0, -1.0, 1.01, ThumbSwipePhaseChanged, NO, kCardW) == ThumbSwipeIgnored);

    // Outward swipe >= 35% of 204 (71.4 pt) dismisses on release and swallows trailing momentum.
    memset(&st, 0, sizeof(st));
    assert(thumbSwipeFeed(&st, -10.0, 0.0, -1.0, 1.0, ThumbSwipePhaseBegan, NO, kCardW) == ThumbSwipeMoved);
    assert(st.active && near(st.offset, -10.0));
    assert(thumbSwipeFeed(&st, -65.0, 0.0, -1.0, 1.5, ThumbSwipePhaseChanged, NO, kCardW) == ThumbSwipeMoved);
    assert(thumbSwipeFeed(&st, 0.0, 0.0, -1.0, 1.8, ThumbSwipePhaseEnded, NO, kCardW) == ThumbSwipeDismiss);
    assert(!st.active && st.swallowMomentum);
    assert(thumbSwipeFeed(&st, -5.0, 0.0, -1.0, 1.82, ThumbSwipePhaseChanged, YES, kCardW) == ThumbSwipeSwallowed);
    assert(thumbSwipeFeed(&st, 0.0, 0.0, -1.0, 1.9, ThumbSwipePhaseEnded, YES, kCardW) == ThumbSwipeSwallowed);
    assert(!st.swallowMomentum);

    // Fast flick (>= 12 pt and >= 420 pt/s) dismisses even below 35% width.
    memset(&st, 0, sizeof(st));
    assert(thumbSwipeFeed(&st, 4.0, 0.0, 1.0, 2.0, ThumbSwipePhaseBegan, NO, kCardW) == ThumbSwipeMoved);
    assert(thumbSwipeFeed(&st, 16.0, 0.0, 1.0, 2.02, ThumbSwipePhaseChanged, NO, kCardW) == ThumbSwipeMoved);
    assert(thumbSwipeFeed(&st, 0.0, 0.0, 1.0, 2.03, ThumbSwipePhaseEnded, NO, kCardW) == ThumbSwipeDismiss);

    // Slow short swipe snaps back; cancelled swipe snaps back even past 35%.
    memset(&st, 0, sizeof(st));
    assert(thumbSwipeFeed(&st, 20.0, 0.0, 1.0, 3.0, ThumbSwipePhaseBegan, NO, kCardW) == ThumbSwipeMoved);
    assert(thumbSwipeFeed(&st, 0.0, 0.0, 1.0, 3.5, ThumbSwipePhaseEnded, NO, kCardW) == ThumbSwipeSnapBack);

    memset(&st, 0, sizeof(st));
    assert(thumbSwipeFeed(&st, 120.0, 0.0, 1.0, 4.0, ThumbSwipePhaseBegan, NO, kCardW) == ThumbSwipeMoved);
    assert(thumbSwipeFeed(&st, 0.0, 0.0, 1.0, 4.05, ThumbSwipePhaseCancelled, NO, kCardW) == ThumbSwipeSnapBack);
    assert(!st.swallowMomentum);

    // Inward swipe never dismisses even with huge travel and velocity.
    memset(&st, 0, sizeof(st));
    assert(thumbSwipeFeed(&st, 200.0, 0.0, -1.0, 5.0, ThumbSwipePhaseBegan, NO, kCardW) == ThumbSwipeMoved);
    assert(near(st.offset, 32.0));
    assert(thumbSwipeFeed(&st, 0.0, 0.0, -1.0, 5.01, ThumbSwipePhaseEnded, NO, kCardW) == ThumbSwipeSnapBack);
}

static void test_dismiss_tooltips(void) {
    @autoreleasepool {
        NSString *tmp = @"/custom/tmp/";
        assert([thumbDismissTooltip(@"/app/hex/screenshots/a.png", tmp) isEqualToString:@"Dismiss · Kept in Screenshots"]);
        assert([thumbDismissTooltip(@"/app/hex/screen-recordings/a.mp4", tmp) isEqualToString:@"Dismiss · Kept in Screen Recordings"]);
        assert([thumbDismissTooltip(@"/home/alex/Desktop/a.png", tmp) isEqualToString:@"Dismiss · Kept in Desktop"]);
        assert([thumbDismissTooltip(@"/app/hex/tmp-recordings/a.mp4", tmp) isEqualToString:@"Dismiss · Not saved"]);
        assert([thumbDismissTooltip(@"/tmp/a.png", tmp) isEqualToString:@"Dismiss · Not saved"]);
        assert([thumbDismissTooltip(@"/custom/tmp/sub/a.png", tmp) isEqualToString:@"Dismiss · Not saved"]);
        assert([thumbDismissTooltip(@"", tmp) isEqualToString:@"Dismiss · Not saved"]);
    }
}

// NSControl's sendAction:to: dispatches via NSApp, which is nil in headless tests.
@interface TestThumbHitButton : ThumbHitButton
@property (nonatomic, assign) NSInteger sentActions;
@property (nonatomic, assign) SEL lastAction;
@end
@implementation TestThumbHitButton
- (BOOL)sendAction:(SEL)action to:(id)target {
    (void)target;
    self.sentActions++;
    self.lastAction = action;
    return YES;
}
@end

static NSEvent *makeMouseEvent(NSEventType type, NSPoint pt) {
    return [NSEvent mouseEventWithType:type
                              location:pt
                         modifierFlags:0
                             timestamp:1.0
                          windowNumber:0
                               context:nil
                           eventNumber:1
                            clickCount:1
                              pressure:(type == NSEventTypeLeftMouseUp ? 0.0f : 1.0f)];
}

static void test_hit_button_click_vs_drag(void) {
    @autoreleasepool {
        NSObject *target = [NSObject new];
        TestThumbHitButton *btn = [[TestThumbHitButton alloc] initWithFrame:NSMakeRect(0, 0, 44, 44)];
        btn.target = target;
        btn.action = @selector(description);
        __block NSInteger drags = 0;
        btn.onBeginDrag = ^(NSEvent *ev) { (void)ev; drags++; };

        // Small jitter (< 4 pt) stays a click.
        [btn mouseDown:makeMouseEvent(NSEventTypeLeftMouseDown, NSMakePoint(10, 10))];
        [btn mouseDragged:makeMouseEvent(NSEventTypeLeftMouseDragged, NSMakePoint(12, 11))];
        [btn mouseUp:makeMouseEvent(NSEventTypeLeftMouseUp, NSMakePoint(12, 11))];
        assert(btn.sentActions == 1 && btn.lastAction == @selector(description) && drags == 0);

        // Drag >= 4 pt forwards drag once and suppresses click on mouseUp.
        [btn mouseDown:makeMouseEvent(NSEventTypeLeftMouseDown, NSMakePoint(10, 10))];
        [btn mouseDragged:makeMouseEvent(NSEventTypeLeftMouseDragged, NSMakePoint(14, 10))];
        [btn mouseDragged:makeMouseEvent(NSEventTypeLeftMouseDragged, NSMakePoint(25, 10))];
        [btn mouseUp:makeMouseEvent(NSEventTypeLeftMouseUp, NSMakePoint(25, 10))];
        assert(btn.sentActions == 1 && drags == 1 && !btn.isHighlighted);
    }
}

static void test_offscreen_card_wiring_and_abi(void) {
    @autoreleasepool {
        // Screenshot card: Pin top-right, state-aware Dismiss tooltip, a11y label stays "Dismiss".
        ThumbCardView *shot = [[ThumbCardView alloc] initWithPath:@"/home/alex/Desktop/shot.png" kind:0 snapshot:NO];
        assert([shot.btnDismiss.accessibilityLabel isEqualToString:@"Dismiss"]);
        assert([shot.btnDismiss.toolTip isEqualToString:@"Dismiss · Kept in Desktop"]);
        assert([shot.btnTopRight.accessibilityLabel isEqualToString:@"Pin to screen"]);
        __block uint64_t lastAct = 0;
        __block NSInteger manualDismisses = 0;
        shot.onAction = ^(ThumbCardView *c, uint64_t a) { (void)c; lastAct = a; };
        shot.onManualDismiss = ^(ThumbCardView *c) { (void)c; manualDismisses++; };
        [shot playClicked:nil];
        assert(lastAct == 0); // ignored on screenshots
        [shot pinClicked:nil];
        assert(lastAct == kThumbActPin);
        [shot dismissClicked:nil];
        assert(manualDismisses == 1);

        // Buttons stay mounted (superview intact, not hidden) but inert & a11y-hidden while dragging.
        shot.hovered = YES;
        assert(!shot.btnCopy.hidden && shot.btnCopy.enabled);
        shot.dragStarted = YES;
        [shot syncButtons];
        assert(shot.btnCopy.superview == shot && !shot.btnCopy.hidden && !shot.btnCopy.enabled);
        assert(!shot.btnCopy.isAccessibilityElement);
        shot.dragStarted = NO;
        [shot syncButtons];
        assert(shot.btnCopy.enabled && shot.btnCopy.isAccessibilityElement);

        NSMenu *shotMenu = [shot buildMenuFull:YES];
        assert([shotMenu itemWithTitle:@"Pin to Screen"] != nil);
        assert([shotMenu itemWithTitle:@"Play"] == nil);
        [shot stop];

        // Recording card: Play top-right and in context menu, emits kThumbActPlay (6).
        ThumbCardView *rec = [[ThumbCardView alloc] initWithPath:@"/app/hex/screen-recordings/clip.mp4" kind:1 snapshot:NO];
        assert([rec.btnTopRight.accessibilityLabel isEqualToString:@"Play"]);
        lastAct = 0;
        rec.onAction = ^(ThumbCardView *c, uint64_t a) { (void)c; lastAct = a; };
        [rec playClicked:nil];
        assert(lastAct == kThumbActPlay);
        NSMenu *recMenu = [rec buildMenuFull:YES];
        assert([recMenu itemWithTitle:@"Play"] != nil);
        assert([recMenu itemWithTitle:@"Pin to Screen"] == nil);
        [rec stop];

        // Host ABI functions: stack order normalization and invalid-input guards (never opens a window).
        assert(hex_mac_thumb_set_stack_order(1) == 1);
        assert(atomic_load(&gThumbStackOrder) == kThumbOrderOldestFirst);
        assert(hex_mac_thumb_set_stack_order(99) == 1);
        assert(atomic_load(&gThumbStackOrder) == kThumbOrderNewestFirst);
        assert(hex_mac_thumb_show_hint(NULL, 0) == 0);
        const uint8_t nulMsg[4] = { 'a', 0, 'b', 'c' };
        assert(hex_mac_thumb_show_hint(nulMsg, 4) == 0);
        assert(hex_mac_thumb_show_hint((const uint8_t *)"x", kHintCap + 1) == 0);
    }
}

static void test_abi_before_nsapp(void) {
    assert(NSApp == nil);
    const uint8_t *msg = (const uint8_t *)"Saved in Desktop";
    assert(hex_mac_thumb_show_hint(msg, 16) == 0);
}

static void test_delete_pending_blocks_drag_swipe_and_eviction(void) {
    @autoreleasepool {
        reset_stack();
        ThumbStackManager *mgr = [ThumbStackManager shared];
        ThumbCardView *oldest = add_headless_card(@"/tmp/captures/pending.png", 0);
        oldest.corner = 2; // BottomLeft: outward swipe is negative X.
        oldest.hovered = YES;
        __block NSInteger manualDismisses = 0;
        oldest.onManualDismiss = ^(ThumbCardView *c) { (void)c; manualDismisses++; };

        [oldest trashClicked:nil];
        assert(oldest.deletePending == YES);

        // Drag from card and forwarded drag from an enabled ThumbHitButton are both blocked.
        [oldest mouseDown:makeMouseEvent(NSEventTypeLeftMouseDown, NSMakePoint(10, 10))];
        [oldest mouseDragged:makeMouseEvent(NSEventTypeLeftMouseDragged, NSMakePoint(30, 10))];
        assert(oldest.dragStarted == NO);
        [oldest.btnCopy mouseDown:makeMouseEvent(NSEventTypeLeftMouseDown, NSMakePoint(50, 70))];
        [oldest.btnCopy mouseDragged:makeMouseEvent(NSEventTypeLeftMouseDragged, NSMakePoint(70, 70))];
        [oldest.btnCopy mouseUp:makeMouseEvent(NSEventTypeLeftMouseUp, NSMakePoint(70, 70))];
        assert(oldest.dragStarted == NO);

        // Manual dismiss and two-finger swipe-to-dismiss are blocked while deletePending.
        [oldest triggerManualDismiss];
        assert(manualDismisses == 0);
        CGEventRef cg = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitPixel, 2, 0, -40);
        assert(cg != NULL);
        CGEventSetIntegerValueField(cg, kCGScrollWheelEventScrollPhase, 1);
        CGEventSetIntegerValueField(cg, kCGScrollWheelEventIsContinuous, 1);
        NSEvent *scrollEv = [NSEvent eventWithCGEvent:cg];
        CFRelease(cg);
        assert(scrollEv != nil && scrollEv.hasPreciseScrollingDeltas);
        [oldest scrollWheel:scrollEv];
        assert(oldest.swipeActive == NO && near(oldest.swipeOffset, 0.0) && manualDismisses == 0);

        // trimToFit skips the deletePending oldest card and evicts the next-oldest idle card.
        ThumbCardView *secondOldest = add_headless_card(@"/tmp/captures/evict-me.png", 0);
        for (NSUInteger i = 0; i < kMaxCardsCap; i++) {
            add_headless_card([NSString stringWithFormat:@"/tmp/captures/c%lu.png", (unsigned long)i], 0);
        }
        [mgr trimToFit];
        assert([mgr.cards indexOfObjectIdenticalTo:oldest] != (NSUInteger)NSNotFound);
        assert([mgr.cards indexOfObjectIdenticalTo:secondOldest] == (NSUInteger)NSNotFound);
        reset_stack();
    }
}

static void test_shutter_and_flight_math(void) {
    // CG global (top-left, y-down) -> AppKit (bottom-left, y-up), including secondary displays.
    NSRect ak = tsf_cg_to_appkit(CGRectMake(100.0, 80.0, 400.0, 300.0), 900.0);
    assert(near(ak.origin.x, 100.0) && near(ak.origin.y, 520.0));
    assert(near(ak.size.width, 400.0) && near(ak.size.height, 300.0));
    NSRect sec = tsf_cg_to_appkit(CGRectMake(1440.0, 0.0, 1920.0, 1080.0), 900.0);
    assert(near(sec.origin.x, 1440.0) && near(sec.origin.y, -180.0) && near(NSMaxY(sec), 900.0));
    NSRect above = tsf_cg_to_appkit(CGRectMake(0.0, -1080.0, 1920.0, 1080.0), 900.0);
    assert(near(above.origin.y, 900.0) && near(NSMaxY(above), 1980.0));
    assert(NSIsEmptyRect(tsf_cg_to_appkit(CGRectMake(0, 0, 0, 10), 900.0)));
    assert(NSIsEmptyRect(tsf_cg_to_appkit(CGRectMake(NAN, 0, 10, 10), 900.0)));
    assert(NSIsEmptyRect(tsf_cg_to_appkit(CGRectMake(0, 0, 10, 10), 0.0)));

    // Shutter peak alpha scales down from 0.80 (tiny) to 0.40 (full display) via sqrt(area share).
    CGSize scr = CGSizeMake(1440.0, 900.0);
    CGFloat pSmall = tsf_flash_peak(CGRectMake(100, 80, 200, 120), scr);
    CGFloat pMid = tsf_flash_peak(CGRectMake(100, 80, 400, 300), scr);
    CGFloat pFull = tsf_flash_peak(CGRectMake(0, 0, 1440, 900), scr);
    assert(pSmall > pMid && pMid > pFull && pMid > 0.6 && near(pFull, kTsfFlashPeakFull));
    assert(near(tsf_flash_peak(CGRectZero, scr), 0.0));

    // Reduce-motion, headless/test, missing NSApp, and invalid rect gates.
    CGRect okR = CGRectMake(10, 10, 300, 200);
    assert(tsf_should_animate(YES, NO, NO, okR) == YES);
    assert(tsf_should_animate(NO, NO, NO, okR) == NO);
    assert(tsf_should_animate(YES, YES, NO, okR) == NO);
    assert(tsf_should_animate(YES, NO, YES, okR) == NO);
    assert(tsf_should_animate(YES, NO, NO, CGRectZero) == NO);
    assert(tsf_is_headless_or_test() == YES);

    // Rect interpolation & corner radius transition.
    CGRect mid = tsf_lerp_rect(CGRectMake(0, 0, 400, 200), CGRectMake(1000, 600, 200, 100), 0.5);
    assert(near(mid.origin.x, 500.0) && near(mid.origin.y, 300.0));
    assert(near(mid.size.width, 300.0) && near(mid.size.height, 150.0));
    assert(near(tsf_corner_radius(0.0, kCardR), 0.0));
    assert(near(tsf_corner_radius(0.5, kCardR), kCardR * 0.5));
    assert(near(tsf_corner_radius(1.5, kCardR), kCardR));

    // Critically-damped 5-track spring: no overshoot, lift leads size, lands cleanly, 60/120 Hz invariant.
    CGRect from = CGRectMake(270.0, 150.0, 900.0, 600.0);
    CGRect to = CGRectMake(1212.0, 24.0, 204.0, 136.0);
    TsfFlight fl = tsf_flight_make(from, to);
    assert(CGRectEqualToRect(tsf_flight_rect(&fl), from) && near(tsf_flight_lift(&fl), 0.0));
    int frames = 0;
    BOOL sawLiftLead = NO;
    while (frames < 240 && tsf_flight_step(&fl, 1.0 / 120.0)) {
        frames++;
        CGRect cur = tsf_flight_rect(&fl);
        assert(cur.origin.x <= to.origin.x + 0.01 && cur.origin.y >= to.origin.y - 0.01);
        assert(cur.size.width >= to.size.width - 0.01 && cur.size.height >= to.size.height - 0.01);
        assert(fabs((cur.size.width / cur.size.height) - 1.5) < 0.02);
        if (frames == 18) {
            CGFloat sizeProg = (from.size.width - cur.size.width) / (from.size.width - to.size.width);
            sawLiftLead = (tsf_flight_lift(&fl) > sizeProg);
        }
    }
    assert(frames > 10 && frames < 100 && sawLiftLead);
    assert(CGRectEqualToRect(tsf_flight_rect(&fl), to) && near(tsf_flight_lift(&fl), 1.0));

    TsfFlight f60 = tsf_flight_make(from, to), f120 = tsf_flight_make(from, to);
    for (int i = 0; i < 15; i++) tsf_flight_step(&f60, 1.0 / 60.0);
    for (int i = 0; i < 30; i++) tsf_flight_step(&f120, 1.0 / 120.0);
    assert(fabs(f60.x.x - f120.x.x) < 0.05 && fabs(f60.w.x - f120.w.x) < 0.05);

    // Pending-rect ring: path matching, one-shot consume, in-place refresh, expiry, overflow, clear.
    TsfPendingRing ring;
    memset(&ring, 0, sizeof(ring));
    CGRect out = CGRectZero;
    assert(!tsf_ring_record(&ring, NULL, okR, 10.0));
    assert(!tsf_ring_record(&ring, "", okR, 10.0));
    assert(!tsf_ring_record(&ring, "/tmp/bad.png", CGRectZero, 10.0));
    assert(tsf_ring_record(&ring, "/tmp/a.png", CGRectMake(1, 2, 100, 80), 10.0));
    assert(tsf_ring_record(&ring, "/tmp/a.png", CGRectMake(5, 6, 200, 120), 10.5));
    assert(!tsf_ring_take(&ring, "/tmp/other.png", 10.6, kTsfExpirySec, &out));
    assert(tsf_ring_take(&ring, "/tmp/a.png", 11.0, kTsfExpirySec, &out));
    assert(CGRectEqualToRect(out, CGRectMake(5, 6, 200, 120)));
    // Consumed once: restored card with the same path must not fly again.
    assert(!tsf_ring_take(&ring, "/tmp/a.png", 11.1, kTsfExpirySec, &out));
    // Expired entry and backwards clock are rejected.
    assert(tsf_ring_record(&ring, "/tmp/old.png", okR, 20.0));
    assert(!tsf_ring_take(&ring, "/tmp/old.png", 20.0 + kTsfExpirySec + 0.01, kTsfExpirySec, &out));
    assert(tsf_ring_record(&ring, "/tmp/future.png", okR, 30.0));
    assert(!tsf_ring_take(&ring, "/tmp/future.png", 29.0, kTsfExpirySec, &out));
    // Ring wraps cleanly past kTsfRingSlots and tsf_note_captured_rect + tsf_cancel_all stay headless-safe.
    for (uint32_t i = 0; i < kTsfRingSlots + 1u; i++) {
        char p[64]; snprintf(p, sizeof p, "/tmp/r%u.png", i);
        assert(tsf_ring_record(&ring, p, okR, 40.0 + i * 0.05));
    }
    assert(!tsf_ring_take(&ring, "/tmp/r0.png", 40.3, kTsfExpirySec, &out));
    assert(tsf_ring_take(&ring, "/tmp/r4.png", 40.3, kTsfExpirySec, &out));
    tsf_note_captured_rect("/tmp/hook.png", okR, 1);
    assert(gTsfFlashes.count == 0 && gTsfFlights.count == 0);
    tsf_cancel_all();
    os_unfair_lock_lock(&gTsfLock);
    BOOL stillThere = tsf_ring_take(&gTsfRing, "/tmp/hook.png", CACurrentMediaTime(), kTsfExpirySec, &out);
    os_unfair_lock_unlock(&gTsfLock);
    assert(!stillThere);
}

int main(void) {
    test_abi_before_nsapp();
    test_abi_guards_without_nsapp();
    test_editor_open_abi_guards();
    test_editor_open_pauses_auto_close();
    test_keyboard_focus_pauses_auto_close();
    test_focus_only_on_key_window_and_hover_resync();
    test_temp_lease_recording_card();
    test_alert_copy_and_buttons();
    test_direct_delete_waits_for_resolve_and_restores_on_failure();
    test_confirm_delete_cancel_and_accept();
    test_clear_during_confirm_does_not_enqueue();
    test_delete_pending_blocks_drag_swipe_and_eviction();
    reset_stack();
    test_drag_threshold();
    test_card_and_badge_layout();
    test_stack_order_and_frames();
    test_swipe_state_machine();
    test_dismiss_tooltips();
    test_hit_button_click_vs_drag();
    test_offscreen_card_wiring_and_abi();
    test_shutter_and_flight_math();
    printf("thumb_stack_tests: ok\n");
    return 0;
}
