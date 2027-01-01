// Headless ASan+UBSan tests for Annotate pen cursor ownership and hover tracking.
// Uses a fixed injected screen point so tests never depend on physical mouse movement.

@interface TestAnnotPanel : HexAnnotPanel
@property (nonatomic) BOOL fakeVisible;
@property (nonatomic) NSInteger fakeWindowNumber;
@end
@implementation TestAnnotPanel
- (BOOL)isVisible { return self.fakeVisible; }
- (NSInteger)windowNumber { return self.fakeWindowNumber; }
@end

@interface TestAnnotController : HexAnnotController
@property (nonatomic) NSPoint fakeMouse;
@end
@implementation TestAnnotController
- (NSPoint)pointerLocation { return self.fakeMouse; }
@end

static TestAnnotPanel *make_test_panel(NSRect frame, NSInteger levelOffset) {
    NSWindowStyleMask m = NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel;
    TestAnnotPanel *p = [[TestAnnotPanel alloc] initWithContentRect:frame
                                                          styleMask:m
                                                            backing:NSBackingStoreBuffered
                                                              defer:NO];
    p.releasedWhenClosed = NO;
    p.level = hg_capture_overlay_level(levelOffset);
    p.ignoresMouseEvents = NO;
    p.fakeVisible = YES;
    return p;
}

static void test_pen_cursor_tracks_mode_and_hover(void) {
    assert(annot_wants_pen_cursor(YES, YES, NO) && !annot_wants_pen_cursor(NO, YES, NO));
    assert(!annot_wants_pen_cursor(YES, NO, NO) && !annot_wants_pen_cursor(YES, YES, YES));
    assert(!annot_wants_pen_cursor(NO, NO, YES));

    HexAnnotController *c = [[HexAnnotController alloc] init];
    c->recActive = YES;
    c->screenFrame = NSMakeRect(0, 0, 800, 600);
    c->targetRect = NSMakeRect(100, 100, 400, 300);
    c->canvas = [[HexAnnotCanvasView alloc] initWithFrame:c->screenFrame];
    c->canvas.ctrl = c;

    // Active-always tracking omits unsupported NSTrackingCursorUpdate and is replaced, not duplicated.
    [c->canvas updateTrackingAreas];
    [c->canvas updateTrackingAreas];
    assert(c->canvas.trackingAreas.count == 1 && c->canvas.trackingAreas[0].owner == c->canvas);
    NSTrackingAreaOptions opts = c->canvas.trackingAreas[0].options;
    NSTrackingAreaOptions want = NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved |
        NSTrackingActiveAlways | NSTrackingInVisibleRect;
    assert((opts & want) == want && (opts & NSTrackingCursorUpdate) == 0);

    NSCursor *pen = annot_pen_cursor(), *arrow = NSCursor.arrowCursor, *ibeam = NSCursor.IBeamCursor;
    [ibeam set];
    [c syncCursorAt:NSMakePoint(200, 200) covered:NO force:YES];
    assert(!c->penCursorSet && NSCursor.currentCursor == ibeam);

    // Turning pen mode on while covered keeps the cursor unchanged until leaving the covering surface.
    [arrow set];
    [c setPen:YES notify:NO];
    [c syncCursorAt:NSMakePoint(200, 200) covered:YES force:YES];
    assert(!c->penCursorSet && NSCursor.currentCursor == arrow);
    [c syncCursorAt:NSMakePoint(200, 200) covered:NO force:YES];
    assert(c->penCursorSet && NSCursor.currentCursor == pen);

    // Leaving the capture rect or becoming covered restores the arrow cursor.
    [c syncCursorAt:NSMakePoint(20, 20) covered:NO force:NO];
    assert(!c->penCursorSet && NSCursor.currentCursor == arrow);
    [c syncCursorAt:NSMakePoint(250, 250) covered:NO force:NO];
    assert(c->penCursorSet && NSCursor.currentCursor == pen);
    [c syncCursorAt:NSMakePoint(250, 250) covered:YES force:YES];
    assert(!c->penCursorSet && NSCursor.currentCursor == arrow);

    // If AppKit resets the cursor while pen mode stays active, the next hover sync restores it.
    [c syncCursorAt:NSMakePoint(250, 250) covered:NO force:NO];
    [arrow set];
    [c syncCursorAt:NSMakePoint(250, 250) covered:NO force:NO];
    assert(c->penCursorSet && NSCursor.currentCursor == pen);

    // Exiting the canvas, toggling pen off, dragging outside, or stopping recording restores the arrow.
    [c->canvas mouseExited:(NSEvent * _Nonnull)nil];
    assert(!c->penCursorSet && NSCursor.currentCursor == arrow);
    [c syncCursorAt:NSMakePoint(250, 250) covered:NO force:YES];
    [c setPen:NO notify:NO];
    assert(!c->penCursorSet && NSCursor.currentCursor == arrow);
    [c setPen:YES notify:NO];
    [c canvasDown:NSMakePoint(250, 250) laser:NO];
    assert(c->penCursorSet && NSCursor.currentCursor == pen);
    [c canvasDrag:NSMakePoint(10, 10)];
    assert(!c->penCursorSet && NSCursor.currentCursor == arrow);
    [c syncCursorAt:NSMakePoint(250, 250) covered:NO force:YES];
    [c stopRecordingParts];
    assert(!c->penCursorSet && NSCursor.currentCursor == arrow);
    [c teardown];
}

static void test_pen_cursor_yields_to_covering_hud(void) {
    NSPoint mouse = NSMakePoint(300, 300);
    NSRect cf = NSMakeRect(100, 100, 400, 400);
    TestAnnotPanel *cp = make_test_panel(cf, 8);
    TestAnnotPanel *hud = make_test_panel(NSMakeRect(mouse.x - 40, mouse.y - 20, 80, 40), 10);
    cp.fakeWindowNumber = 10;
    hud.fakeWindowNumber = 20;

    // Window ownership: higher visible mouse-accepting HUD covers; passthrough/hidden/lower/outside do not.
    assert(annot_canvas_covered(cp, mouse, @[cp, hud], 0, nil));
    hud.ignoresMouseEvents = YES;
    assert(!annot_canvas_covered(cp, mouse, @[cp, hud], 0, nil));
    hud.ignoresMouseEvents = NO;
    hud.fakeVisible = NO;
    assert(!annot_canvas_covered(cp, mouse, @[cp, hud], 0, nil));
    hud.fakeVisible = YES;
    hud.alphaValue = 0.0;
    assert(!annot_canvas_covered(cp, mouse, @[cp, hud], 0, nil));
    hud.alphaValue = 1.0;
    assert(!annot_canvas_covered(cp, NSMakePoint(mouse.x + 120, mouse.y), @[cp, hud], 0, nil));
    hud.level = hg_capture_overlay_level(7);
    assert(!annot_canvas_covered(cp, mouse, @[cp, hud], 0, nil));
    hud.level = hg_capture_overlay_level(8);
    assert(annot_canvas_covered(cp, mouse, @[cp, hud], 0, @[@20, @10]));
    assert(!annot_canvas_covered(cp, mouse, @[cp, hud], 0, @[@10, @20]));
    assert(annot_canvas_covered(cp, mouse, @[cp], 99, @[@99, @10]));
    assert(!annot_canvas_covered(cp, mouse, @[cp], 99, @[@10, @99]));

    // Canvas-only open sync over a covering recording HUD (level 10) keeps the HUD's pointing hand.
    hud.level = hg_capture_overlay_level(10);
    cp.fakeWindowNumber = 0; // keep headless syncCursor: off live WindowServer window numbers
    TestAnnotController *c = [[TestAnnotController alloc] init];
    c.fakeMouse = mouse;
    c->recActive = YES;
    c->canvasOnly = YES;
    c->passthrough = NO;
    c->screenFrame = cf;
    c->targetRect = NSMakeRect(0, 0, 400, 400);
    c->canvasPanel = cp;
    c->canvas = [[HexAnnotCanvasView alloc] initWithFrame:c->targetRect];
    c->canvas.ctrl = c;
    NSCursor *pen = annot_pen_cursor(), *arrow = NSCursor.arrowCursor, *hand = NSCursor.pointingHandCursor;
    [hand set];
    [c syncCursor:YES];
    assert(!c->penCursorSet && NSCursor.currentCursor == hand);
    [c->canvas mouseEntered:(NSEvent * _Nonnull)nil];
    assert(!c->penCursorSet && NSCursor.currentCursor == hand);

    // Once the HUD no longer covers the pointer, enter and move acquire and maintain the pen cursor.
    [hud setFrame:NSMakeRect(mouse.x + 100, mouse.y + 100, 80, 40) display:NO];
    [c->canvas mouseEntered:(NSEvent * _Nonnull)nil];
    assert(c->penCursorSet && NSCursor.currentCursor == pen);
    [arrow set];
    [c->canvas mouseMoved:(NSEvent * _Nonnull)nil];
    assert(c->penCursorSet && NSCursor.currentCursor == pen);

    // Exiting onto a HUD that already set pointingHandCursor must not clobber it with the arrow.
    [hand set];
    [c->canvas mouseExited:(NSEvent * _Nonnull)nil];
    assert(!c->penCursorSet && NSCursor.currentCursor == hand);
    [c->canvas mouseEntered:(NSEvent * _Nonnull)nil];
    assert(c->penCursorSet && NSCursor.currentCursor == pen);
    hud.fakeVisible = NO;
    cp.fakeVisible = NO;
    [hud close];
    [c teardown];
    assert(!c->penCursorSet && NSCursor.currentCursor == arrow);
}

static void test_pen_cursor_reconciles_on_mouse_up_after_drag_out(void) {
    NSRect cf = NSMakeRect(100, 100, 400, 400);
    TestAnnotPanel *cp = make_test_panel(cf, 8);
    cp.fakeWindowNumber = 0;
    TestAnnotPanel *hud = make_test_panel(NSMakeRect(260, 280, 80, 40), 10);
    hud.fakeVisible = NO;

    TestAnnotController *c = [[TestAnnotController alloc] init];
    c->recActive = YES;
    c->canvasOnly = YES;
    c->passthrough = NO;
    c->screenFrame = cf;
    c->targetRect = NSMakeRect(100, 100, 200, 200);
    c->canvasPanel = cp;
    c->canvas = [[HexAnnotCanvasView alloc] initWithFrame:NSMakeRect(0, 0, 400, 400)];
    c->canvas.ctrl = c;

    NSPoint insideScreen = NSMakePoint(300, 300);
    NSPoint outsideScreen = NSMakePoint(120, 480); // outside targetRect, still inside screenFrame
    NSPoint inside = [c canvasPoint:insideScreen];
    NSPoint outside = [c canvasPoint:outsideScreen];
    assert(NSPointInRect(inside, c->targetRect));
    assert(!NSPointInRect(outside, c->targetRect) && NSPointInRect(outsideScreen, cf));

    NSCursor *pen = annot_pen_cursor(), *arrow = NSCursor.arrowCursor, *hand = NSCursor.pointingHandCursor;

    // Drag out of the capture rect (ending the stroke), drag back in, and release without moving again.
    c.fakeMouse = insideScreen;
    [c canvasDown:inside laser:NO];
    assert(c->active != nil && c->penCursorSet && NSCursor.currentCursor == pen);
    c.fakeMouse = outsideScreen;
    [c canvasDrag:outside];
    assert(c->active == nil && !c->penCursorSet && NSCursor.currentCursor == arrow);
    c.fakeMouse = insideScreen;
    [c canvasDrag:inside];
    assert(c->active == nil && !c->penCursorSet && NSCursor.currentCursor == arrow);
    [c canvasUp:inside];
    assert(c->active == nil && c->penCursorSet && NSCursor.currentCursor == pen);

    // Releasing while still outside the capture rect keeps the arrow cursor.
    [c canvasDown:inside laser:NO];
    c.fakeMouse = outsideScreen;
    [c canvasDrag:outside];
    [c canvasUp:outside];
    assert(c->active == nil && !c->penCursorSet && NSCursor.currentCursor == arrow);

    // Releasing back inside over a covering HUD yields to the HUD's cursor.
    c.fakeMouse = insideScreen;
    [c canvasDown:inside laser:NO];
    c.fakeMouse = outsideScreen;
    [c canvasDrag:outside];
    hud.fakeVisible = YES;
    [hand set];
    c.fakeMouse = insideScreen;
    [c canvasDrag:inside];
    [c canvasUp:inside];
    assert(c->active == nil && !c->penCursorSet && NSCursor.currentCursor == hand);

    hud.fakeVisible = NO;
    cp.fakeVisible = NO;
    [hud close];
    [c teardown];
}
