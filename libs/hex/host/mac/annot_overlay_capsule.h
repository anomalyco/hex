// Frame clock, panel placement, picker keyboard routing and post-capture result states for
// annot_overlay_mac.m. Nothing here polls: a display link runs only while something moves, and a
// one-shot timer waits for the next thing due.
@implementation HexAnnotLink
- (void)tick:(CADisplayLink *)link {
    HexAnnotController *c = self.ctrl;
    if (c) [c frameAt:link.targetTimestamp > 0.0 ? link.targetTimestamp : CACurrentMediaTime()];
}
@end

// Screen space below the menu bar. Once that hides itself, the notch still has to be cleared.
static NSRect annot_open_area(NSScreen *s) {
    NSRect vf = s.visibleFrame;
    CGFloat over = NSMaxY(vf) - (NSMaxY(s.frame) - s.safeAreaInsets.top);
    if (over > 0.0) vf.size.height -= over;
    return vf;
}
static id annot_small_image(NSString *path, NSInteger px) {
    CGImageSourceRef src = CGImageSourceCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:path], NULL);
    if (!src) return nil;
    NSDictionary *o = @{ (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
                         (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
                         (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(px) };
    CGImageRef img = CGImageSourceCreateThumbnailAtIndex(src, 0, (__bridge CFDictionaryRef)o);
    CFRelease(src);
    return (__bridge_transfer id)img;
}

@implementation HexAnnotController (Capsule)
// ---- Frame clock: up to 120 Hz while springs move, paused the moment nothing does ----
- (void)setPace:(int)need {
    if (need == pace) return;
    pace = need;
    if (need == AC_FRAMES_NONE) { link.paused = YES; return; }
    link.preferredFrameRateRange = need == AC_FRAMES_SPRING ? CAFrameRateRangeMake(80.0f, 120.0f, 120.0f)
                                 : need == AC_FRAMES_METER ? CAFrameRateRangeMake(60.0f, 120.0f, 120.0f)
                                                           : CAFrameRateRangeMake(30.0f, 60.0f, 60.0f);
    link.paused = NO;
}
- (void)runFrames {
    // The link follows whichever display its window is on, so it waits for the window to be there.
    HexAnnotPanel *p = capsulePanel.isVisible ? capsulePanel : canvasPanel.isVisible ? canvasPanel : nil;
    if (!p) return;
    if (!link) {
        HexAnnotLink *t = [[HexAnnotLink alloc] init];
        t.ctrl = self;
        link = [p displayLinkWithTarget:t selector:@selector(tick:)];
        link.paused = YES;
        [link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    }
    [self setPace:AC_FRAMES_SPRING];
}
- (void)capsuleNeedsFrames { [self runFrames]; }
- (void)frameAt:(double)nowSec {
    uint64_t now = annot_now_ms();
    int need = recActive && canvas && [self tickCanvas:now] ? AC_FRAMES_SPRING : AC_FRAMES_NONE;
    HexAnnotCapsuleView *cv = capView;
    if (cv) {
        [self syncPointer];
        if (recActive && !haveElapsed) [self showElapsed:now - openedAt];
        need = MAX(need, [cv stepTo:nowSec]);
        if (ac_stage_gone(&cv->stage)) { [self finishLeaving]; return; }
        if (dropRoom && !cv->dropOpen && !cv->alwaysOpen && cv->stage.h.x == AC_H) [self placePanel:YES];
    }
    [self setPace:need];
    [self armDeadline];
}
- (void)shine:(HexAnnotStroke *)s at:(uint64_t)relNow {
    if (!s->beam) { s->beam = annot_beam_layer(); [canvas.layer addSublayer:s->beam]; }
    annot_beam_aim(s->beam, s, relNow);
}
// Everything drawn goes at once.
- (void)wipe {
    if (canvasOnly) annot_srfx_clear(0u);
    if (active) [active->beam removeFromSuperlayer];
    for (HexAnnotStroke *s in strokes) [s->beam removeFromSuperlayer];
    active = nil;
    activeFromPtr = NO;
    [strokes removeAllObjects];
    canvas.needsDisplay = YES;
}
- (BOOL)tickCanvas:(uint64_t)now {
    BOOL busy = NO;
    if (!canvasOnly) [self updatePointerDraw];
    if (ptrArmed) { [self pointerMoved]; busy = YES; }
    if (holdDraw || active) busy = YES;
    uint64_t relNow = now > capStart ? (now - capStart) : 0;
    if (active && active->laser) [self shine:active at:relNow];
    NSUInteger hold = canvasOnly ? 1800 : 650;
    for (NSInteger i = (NSInteger)strokes.count - 1; i >= 0; i--) {
        HexAnnotStroke *s = strokes[(NSUInteger)i];
        if (s->laser) {
            if (s->t1 + HEX_ANNOT_LASER_TAIL_MS >= relNow) { [self shine:s at:relNow]; busy = YES; continue; }
            [s->beam removeFromSuperlayer];
            [strokes removeObjectAtIndex:(NSUInteger)i];
            continue;
        }
        uint64_t age = now > s->liftAt ? now - s->liftAt : 0;
        if ([self alphaFor:s now:now] <= 0.0) {
            [canvas setNeedsDisplayInRect:annot_pad(s->bbox, kInkWidth * 2.5)];
            [strokes removeObjectAtIndex:(NSUInteger)i];
            continue;
        }
        busy = YES;
        if (age > hold) [canvas setNeedsDisplayInRect:annot_pad(s->bbox, kInkWidth * 2.5)];
    }
    return busy;
}

// ---- Deadlines ----
// A sleeping display stops the link. Whatever it left halfway in or out by then is finished without it.
static const uint64_t AC_STALL_MS = 800;
// How far a pointer resting on the capsule may stretch Undo. src/annotate/capsule.blood honours it for 30 s past
// its own deadline, so a ring that still shows time left always works.
static const uint64_t AC_UNDO_STRETCH_MS = 25000;
- (uint64_t)nextDeadline:(uint64_t)now {
    HexAnnotCapsuleView *cv = capView;
    if (!cv) return 0;
    if (dismissing) return turnAt + AC_STALL_MS;
    uint64_t at = copiedUntil ? copiedUntil : UINT64_MAX, seen = MAX(resShownAt, hoverLeftAt);
    if (cv->stage.alpha.x < 1.0) at = MIN(at, turnAt + AC_STALL_MS);
    NSInteger m = cv->mode;
    if (cv->dropOpen) {
        double half = AC_CARET_HALF * 1000.0, from = cv->picker->caretOriginSec * 1000.0, since = fmax(0.0, (double)now - from);
        if (since < AC_CARET_REST * 1000.0) at = MIN(at, (uint64_t)ceil(from + (floor(since / half) + 1.0) * half));
    }
    if (m == AC_PROCESSING || m == AC_SENDING) at = MIN(at, resShownAt + (localProcessing ? 8000u : 45000u));
    else if (m == AC_SENT && cv->alwaysOpen) { /* pause Undo ring and auto-dismiss while configuring */ }
    else if (m == AC_SENT && cv->undoWindowMs > 0) at = MIN(at, cv->undoHeld ? undoLimit - MIN(undoLimit, cv->undoHeldLeftMs) : cv->undoUntilMs);
    else if (!held) {
        if (m == AC_REC && cv->confirmDiscard) at = MIN(at, MAX(confirmAt, hoverLeftAt) + 4000);
        else if (m == AC_SAVED && !cv->dropOpen) at = MIN(at, seen + 25000);
        else if (m == AC_SENT) at = MIN(at, seen + 4000);
        else if (m == AC_ERROR) at = MIN(at, seen + 6500);
    }
    return at == UINT64_MAX ? 0 : at;
}
- (void)armDeadline {
    uint64_t now = annot_now_ms(), at = [self nextDeadline:now];
    if (at == deadlineAt && (at == 0 || deadline.valid)) return;
    [deadline invalidate];
    deadline = nil;
    deadlineAt = at;
    if (at == 0) return;
    double wait = at > now ? (double)(at - now) / 1000.0 : 0.0;
    __weak HexAnnotController *ws = self;
    deadline = [NSTimer timerWithTimeInterval:wait repeats:NO block:^(NSTimer *t) {
        (void)t;
        HexAnnotController *s = ws;
        if (!s) return;
        s->deadlineAt = 0;
        [s runDeadlines:annot_now_ms()];
        [s armDeadline];
    }];
    deadline.tolerance = MIN(0.03, wait * 0.1);
    [NSRunLoop.mainRunLoop addTimer:deadline forMode:NSRunLoopCommonModes];
}
- (void)runDeadlines:(uint64_t)now {
    HexAnnotCapsuleView *cv = capView;
    if (!cv) return;
    if (dismissing) { if (now >= turnAt + AC_STALL_MS) [self finishLeaving]; return; }
    if (cv->stage.alpha.x < 1.0 && now >= turnAt + AC_STALL_MS) {
        ac_stage_settle(&cv->stage);
        [cv sync];
    }
    uint64_t seen = MAX(resShownAt, hoverLeftAt), idle = held || now < seen ? 0 : now - seen;
    NSInteger m = cv->mode;
    if (cv->dropOpen) { // the caret blinks by the clock, which stands still while no frames run
        cv->clock = (double)now / 1000.0;
        [cv redrawList];
    }
    if (copiedUntil && now >= copiedUntil) {
        copiedUntil = 0;
        cv->copied = NO;
        [self relayoutCapsule:YES];
    }
    if (m == AC_REC) {
        if (cv->confirmDiscard && !held && now >= MAX(confirmAt, hoverLeftAt) + 4000) {
            cv->confirmDiscard = NO;
            [self relayoutCapsule:YES];
        }
    } else if (m == AC_PROCESSING || m == AC_SENDING) {
        if (now >= resShownAt + (localProcessing ? 8000u : 45000u)) [self dismissResult:NO];
    } else if (m == AC_SENT && cv->alwaysOpen) {
        // Paused while the inline Always… configurator is open.
    } else if (m == AC_SENT && cv->undoWindowMs > 0) {
        if (cv->undoHeld && now + cv->undoHeldLeftMs >= undoLimit) [self holdUndo:NO at:now];
        else if (![cv undoActiveAt:now]) {
            // The chip goes and the pill closes up around the rest, then stays long enough to read.
            cv->undoWindowMs = 0;
            resShownAt = cv->alwaysState == 1 ? now : now - 2500;
            [self relayoutCapsule:YES];
        }
    } else if ((m == AC_SAVED && !cv->dropOpen && idle >= 25000) || (m == AC_SENT && idle >= 4000) || (m == AC_ERROR && idle >= 6500)) {
        [self dismissResult:YES];
    }
}

// ---- Panel: one size and place that suit every state, so the island moves inside it on its own springs ----
// The window server and Core Animation move things in frames of their own, so a panel that moves or grows under a
// morph jolts it. This one does only when the island is dragged, or a list opens where there is no room below.
static const CGFloat AC_ROOM = 760.0;
typedef struct { NSRect frame; double x; } AcPlace; // the panel, and how far from its middle the pill rests
// `tall` is how far the list reaches below the pill, and `open` whether it has to stay on screen.
static AcPlace annot_place(NSRect area, CGFloat midX, CGFloat topY, CGFloat pillW, CGFloat tall, BOOL open) {
    CGFloat W = AC_SAVED_MAX_W + 2.0 * AC_PAD_X, half = pillW * 0.5 + 12.0, most = AC_SAVED_MAX_W * 0.5 + 12.0;
    CGFloat x = MIN(MAX(midX, NSMinX(area) + half), NSMaxX(area) - half);
    CGFloat mid = NSWidth(area) >= 2.0 * most ? MIN(MAX(midX, NSMinX(area) + most), NSMaxX(area) - most) : NSMidX(area);
    CGFloat top = MIN(MAX(topY, NSMinY(area) + 8.0 + AC_H + (open ? tall : 0.0)), NSMaxY(area) - 4.0);
    CGFloat H = AC_PAD_TOP + AC_H + AC_PAD_BOT + ceil(MAX(tall, MIN(AC_ROOM, top - AC_H - NSMinY(area))));
    NSRect f = NSMakeRect(round(mid - W * 0.5), round(top) + AC_PAD_TOP - H, W, H);
    return (AcPlace){ f, round(x) - NSMidX(f) };
}
- (void)buildCapsule {
    if (capsulePanel) return;
    NSRect f = NSMakeRect(0, 0, AC_SAVED_MAX_W + 2.0 * AC_PAD_X, AC_H + AC_PAD_TOP + AC_PAD_BOT + AC_ROOM);
    HexAnnotPanel *p = annot_make_panel(f, 12, @"HexAnnotCapsule");
    hg_overlay_apply_sharing(p);
    p.hasShadow = NO; // the shell casts its own inside AC_PAD_*
    p.ignoresMouseEvents = YES;
    p.acceptsMouseMovedEvents = YES;
    p.movableByWindowBackground = NO;
    HexAnnotCapsuleView *cv = [[HexAnnotCapsuleView alloc] initWithFrame:f];
    cv.host = self;
    [cv->shell useGlass:YES on:cv];
    cv.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    p.contentView = cv;
    capView = cv;
    capsulePanel = p;
    [self installPointerMonitors];
}
// A capsule still on screen becomes the next recording's, so the pill morphs instead of blinking.
- (void)adoptCapsuleFrom:(HexAnnotController *)o {
    [o setDropOpen:NO animate:YES];
    [o setAlwaysOpen:NO animate:YES];
    capsulePanel = o->capsulePanel;
    capView = o->capView;
    placed = o->placed;
    anchorX = o->anchorX;
    anchorTop = o->anchorTop;
    dropRoom = o->dropRoom;
    thumbPathCur = o->thumbPathCur;
    thumbGone = o->thumbGone;
    o->capsulePanel = nil;
    o->capView = nil;
    capView.host = self;
    capView->confirmDiscard = capView->copied = capView->undoHeld = NO;
    capView->undoWindowMs = capView->elapsedMs = 0;
    capView->alwaysState = 0;
    if (capView->mode != AC_REC) capView->meter = (HgMeter){ 0 }; // what the last recording ended on
    capView->pressed = AC_HIT_NONE;
    [self installPointerMonitors];
}
// The screen the pill is on, or for a panel not placed yet, the one it is about to open on.
- (NSScreen *)home {
    NSScreen *now = capsulePanel.screen;
    if (placed.size.width <= 0.0) return screen ?: now;
    NSRect f = capsulePanel.frame;
    NSPoint pill = NSMakePoint(NSMidX(f) + capView->stage.dx.x, NSMaxY(f) - AC_PAD_TOP - capView->stage.dy.x - AC_H * 0.5);
    for (NSScreen *s in NSScreen.screens) if (NSPointInRect(pill, s.frame)) return s;
    return now ?: screen;
}
- (void)relayoutCapsule:(BOOL)animate {
    HexAnnotCapsuleView *cv = capView;
    if (!capsulePanel || !cv || dismissing) return;
    NSScreen *sc = [self home];
    CGFloat room = sc ? annot_open_area(sc).size.width - 24.0 : AC_SAVED_MAX_W;
    cv->stage.reduced = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    [cv layoutWithMaxWidth:MIN(AC_SAVED_MAX_W, MAX(160.0, room)) animate:animate];
    [self placePanel:animate];
    [self runFrames];
    [self armDeadline];
}
// The island rests centred AC_TOP_GAP below the menu bar, or wherever it was dragged, nudged only as far
// as it and an open list need to stay on screen. When the panel has to move, the island holds still
// and springs over.
- (void)placePanel:(BOOL)animate {
    HexAnnotCapsuleView *cv = capView;
    HexAnnotPanel *p = capsulePanel;
    NSScreen *sc = [self home];
    if (!cv || !p || !sc) return;
    NSRect vf = annot_open_area(sc), cur = p.frame;
    BOOL first = placed.size.width <= 0.0;
    if (first) {
        anchorX = NSMidX(vf);
        anchorTop = NSMaxY(vf) - AC_TOP_GAP;
    } else if (NSMinX(cur) != NSMinX(placed) || NSMaxY(cur) != NSMaxY(placed)) { // dragged
        anchorX = NSMidX(cur) + cv->stage.dx.x;
        anchorTop = NSMaxY(cur) - AC_PAD_TOP - cv->stage.dy.x;
        placed = cur;
        if (NSEvent.pressedMouseButtons & 1) return;
    }
    BOOL sheetOpen = cv->dropOpen || cv->alwaysOpen;
    dropRoom = sheetOpen || cv->stage.h.x > AC_H;
    CGFloat below = dropRoom ? ceil(MAX(cv->stage.h.x, cv->stage.h.to) - AC_H) + 8.0 : 0.0; // 8 for the spring to pass its mark
    AcPlace at = annot_place(vf, anchorX, anchorTop, cv->stage.w.to, below, sheetOpen);
    if (first || !animate) {
        cv->stage.dx = hg_at(at.x);
        cv->stage.dy = hg_at(0.0);
    } else {
        cv->stage.dx.x += NSMidX(cur) - NSMidX(at.frame);
        cv->stage.dy.x += NSMaxY(at.frame) - NSMaxY(cur);
        cv->stage.dx.to = at.x;
    }
    if (!NSEqualRects(at.frame, cur)) [p setFrame:at.frame display:p.isVisible];
    placed = p.frame;
    [cv sync]; // where it was on screen, in this same frame
    [self syncPointer];
}

// ---- Pointer ----
// AppKit lets clicks through transparent pixels only until ignoresMouseEvents is first set, and even
// then the shadow would catch them. So the panel takes the mouse only while the pointer is over the
// visible pill or picker, checked on every pointer move and every frame.
- (void)installPointerMonitors {
    if (mouseLocal || mouseGlobal) return;
    __weak HexAnnotController *ws = self;
    NSEventMask m = NSEventMaskMouseMoved | NSEventMaskLeftMouseDragged | NSEventMaskLeftMouseUp;
    mouseLocal = [NSEvent addLocalMonitorForEventsMatchingMask:m handler:^NSEvent *(NSEvent *e) { [ws syncPointer]; return e; }];
    mouseGlobal = [NSEvent addGlobalMonitorForEventsMatchingMask:m handler:^(NSEvent *e) { (void)e; [ws syncPointer]; }];
}
- (NSPoint)capsulePoint {
    return [capView convertPoint:[capsulePanel convertPointFromScreen:NSEvent.mouseLocation] fromView:nil];
}
- (BOOL)overCapsule {
    return capView && capsulePanel && !dismissing && [capView hitAt:[self capsulePoint]] != AC_HIT_NONE;
}
- (void)syncPointer {
    HexAnnotPanel *p = capsulePanel;
    if (!capView || !p) return;
    BOOL mine = !p.ignoresMouseEvents, down = (NSEvent.pressedMouseButtons & 1) != 0;
    if (down && mine && !dismissing) return; // a press keeps the capsule until it lets go
    BOOL over = !down && [self overCapsule];  // a drag from elsewhere only passes across it
    if (over != mine) p.ignoresMouseEvents = !over;
    [capView hoverAt:[self capsulePoint] over:over];
    [self syncCursor:(over != mine)];
}
- (void)capsulePointer:(BOOL)inside {
    NSPoint at = NSEvent.mouseLocation;
    if (!inside) restAt = at;
    BOOL on = annot_holds(inside, held, restAt, at);
    if (on != held) [self hold:on];
}
- (void)hold:(BOOL)on {
    uint64_t now = annot_now_ms();
    held = on;
    if (!on) hoverLeftAt = now;
    if (capView && capView->mode == AC_SENT && capView->undoWindowMs > 0) [self holdUndo:(on || capView->alwaysOpen) at:now];
    [self armDeadline];
}
- (void)holdUndo:(BOOL)on at:(uint64_t)now {
    HexAnnotCapsuleView *cv = capView;
    if (cv->undoHeld == on) return;
    if (on) {
        uint64_t left = now < cv->undoUntilMs ? cv->undoUntilMs - now : 0;
        if (!cv->alwaysOpen && now + left >= undoLimit) return; // stretched as far as it goes
        cv->undoHeldLeftMs = left;
    } else {
        cv->undoUntilMs = MIN(now + cv->undoHeldLeftMs, undoLimit);
    }
    cv->undoHeld = on;
    [self runFrames];
}

// ---- Recording readout and draw button ----
- (void)showElapsed:(uint64_t)ms {
    HexAnnotCapsuleView *cv = capView;
    BOOL turned = ms / 1000 != cv->elapsedMs / 1000;
    cv->elapsedMs = ms;
    if (turned && cv->mode == AC_REC) [cv layoutWithMaxWidth:cv->dropMax animate:YES];
}
- (void)applyElapsed:(uint64_t)ms mic:(float)mic {
    haveElapsed = YES;
    if (!capView || capView->mode != AC_REC || !recActive) return;
    hg_meter_feed(&capView->meter, mic);
    [self showElapsed:ms];
    if (pace == AC_FRAMES_NONE) [self runFrames];
}
// Read from the event source, not from events: Shift counts whichever app is in front.
- (void)syncPen {
    HexAnnotCapsuleView *cv = capView;
    if (!cv) return;
    AcPenState s = { 0 };
    if (recActive && !canvasOnly) {
        s = annot_pen_state(CGEventSourceFlagsState(kCGEventSourceStateCombinedSessionState), penToggle, holdDraw, waitShiftUp,
                            active != nil, active && active->laser);
    }
    AcPen was = cv->pen;
    ac_pen_aim(&cv->pen, s);
    if (was.on.to != cv->pen.on.to || was.depth.to != cv->pen.depth.to || was.laser.to != cv->pen.laser.to) [self runFrames];
}

// ---- Capsule host ----
- (void)sendSessionOrigIndex:(uint64_t)origIdx remember:(BOOL)remember {
    if (origIdx >= ANNOT_ACT_SEND_SPAN) return;
    annot_push_result_action((remember ? ANNOT_ACT_SEND_ALWAYS : ANNOT_ACT_SEND) + origIdx);
    [self setDropOpen:NO animate:YES];
}
- (BOOL)handlePickerKey:(NSEvent *)e {
    HexAnnotCapsuleView *cv = capView;
    if (!cv || !cv->dropOpen || dismissing) return NO;
    BOOL close = NO, send = NO, rem = NO;
    if (![cv->picker handleKeyCode:e.keyCode chars:e.characters mods:e.modifierFlags outClose:&close outSend:&send outRemember:&rem]) return NO;
    if (close) {
        [self setDropOpen:NO animate:YES];
    } else if (send) {
        HexAnnotSessionRow *row = [cv->picker selectedRow];
        if (row) [self sendSessionOrigIndex:row->origIndex remember:rem];
    } else {
        [cv fitSheet];
        [self placePanel:YES];
        [self runFrames];
        [self armDeadline];
    }
    return YES;
}
- (void)capsuleHit:(NSInteger)hit shift:(BOOL)shift {
    HexAnnotCapsuleView *cv = capView;
    if (!cv || dismissing) return;
    if (hit >= AC_HIT_ROW) {
        NSInteger fi = hit - AC_HIT_ROW;
        if (cv->mode == AC_SAVED && fi < (NSInteger)cv->picker->filtered.count) {
            [self sendSessionOrigIndex:cv->picker->filtered[(NSUInteger)fi]->origIndex remember:shift || cv->picker->alwaysChecked];
        }
        return;
    }
    switch (hit) {
    case AC_HIT_PEN: [self setPen:!penToggle notify:YES]; break;
    case AC_HIT_STOP: if (annot_set_action_for(openSeq, ANNOT_ACT_DONE)) stopRequested = YES; break;
    case AC_HIT_X: case AC_HIT_KEEP:
        cv->confirmDiscard = hit == AC_HIT_X;
        confirmAt = annot_now_ms();
        [self relayoutCapsule:YES];
        break;
    case AC_HIT_DISCARD:
        if (annot_set_action_for(openSeq, ANNOT_ACT_CANCEL)) [self wipe];
        break;
    case AC_HIT_THUMB: annot_push_result_action(ANNOT_ACT_INSPECT); break;
    case AC_HIT_COPY:
        annot_push_result_action(ANNOT_ACT_COPY);
        cv->copied = YES;
        copiedUntil = annot_now_ms() + 1400;
        [self relayoutCapsule:YES];
        break;
    case AC_HIT_SEND:
        if (cv->picker->all.count == 0) break;
        [self sendSessionOrigIndex:cv->picker->all[0]->origIndex remember:shift || (cv->dropOpen && cv->picker->alwaysChecked)];
        break;
    case AC_HIT_CHEVRON: [self setDropOpen:!cv->dropOpen animate:YES]; break;
    case AC_HIT_ALWAYS_TOGGLE:
        cv->picker->alwaysChecked = !cv->picker->alwaysChecked;
        [self runFrames];
        break;
    case AC_HIT_ALWAYS_POST:
        if (cv->mode != AC_SENT || cv->alwaysState <= 0) break;
        if (cv->alwaysPop->scopes.count > 0) [self setAlwaysOpen:!cv->alwaysOpen animate:YES];
        else if (cv->alwaysState == 1) annot_push_result_action(ANNOT_ACT_ALWAYS);
        break;
    case AC_HIT_ALWAYS_LEFT:
        if (!cv->alwaysOpen) break;
        if (cv->alwaysState == 2) annot_push_result_action(ANNOT_ACT_ALWAYS_REMOVE);
        [self setAlwaysOpen:NO animate:YES];
        break;
    case AC_HIT_ALWAYS_SAVE:
        [self commitAlways];
        break;
    case AC_HIT_UNDO: if (cv->mode == AC_SENT && cv->undoWindowMs > 0) annot_push_result_action(ANNOT_ACT_UNDO); break;
    case AC_HIT_DISMISS: [self dismissResult:YES]; break;
    default:
        if (cv->alwaysOpen && hit >= AC_HIT_ALWAYS_SCOPE && hit < AC_HIT_ALWAYS_SCOPE + AC_MAX_ALWAYS_SCOPES) {
            NSInteger si = hit - AC_HIT_ALWAYS_SCOPE;
            if (si < (NSInteger)cv->alwaysPop->scopes.count) {
                cv->alwaysPop->selScope = si;
                [cv fitSheet];
                [cv sync];
                [self runFrames];
            }
        } else if (cv->alwaysOpen && hit >= AC_HIT_ALWAYS_DEST && hit < AC_HIT_ALWAYS_DEST + AC_MAX_ALWAYS_DESTS) {
            NSInteger di = hit - AC_HIT_ALWAYS_DEST;
            if (di < (NSInteger)cv->alwaysPop->dests.count) {
                cv->alwaysPop->selDest = di;
                [cv fitSheet];
                [cv sync];
                [self runFrames];
            }
        }
        break;
    }
}
- (void)commitAlways {
    HexAnnotCapsuleView *cv = capView;
    if (!cv || !cv->alwaysOpen || cv->mode != AC_SENT) return;
    HexAnnotAlwaysState *ap = cv->alwaysPop;
    if (cv->alwaysState == 1 || [ap selectionChanged]) {
        NSInteger s = ap->selScope, d = ap->selDest;
        if (s >= 0 && s < AC_MAX_ALWAYS_SCOPES && d >= 0 && d < AC_MAX_ALWAYS_DESTS &&
            s < (NSInteger)ap->scopes.count && (ap->dests.count == 0 ? d == 0 : d < (NSInteger)ap->dests.count)) {
            annot_push_result_action(ANNOT_ACT_ALWAYS_SAVE_BASE + (uint64_t)s * 4u + (uint64_t)d);
        }
    }
    [self setAlwaysOpen:NO animate:YES];
}
- (BOOL)handleAlwaysKey:(NSEvent *)e {
    HexAnnotCapsuleView *cv = capView;
    if (!cv || !cv->alwaysOpen || dismissing) return NO;
    BOOL close = NO, commit = NO;
    if (![cv->alwaysPop handleKeyCode:e.keyCode outClose:&close outCommit:&commit]) return NO;
    if (close) [self setAlwaysOpen:NO animate:YES];
    else if (commit) [self commitAlways];
    else { [cv fitSheet]; [cv sync]; [self runFrames]; }
    return YES;
}
- (void)setAlwaysOpen:(BOOL)open animate:(BOOL)anim {
    HexAnnotCapsuleView *cv = capView;
    if (!cv || cv->alwaysOpen == open) return;
    if (open && (cv->mode != AC_SENT || cv->alwaysState <= 0 || cv->alwaysPop->scopes.count == 0)) return;
    uint64_t now = annot_now_ms();
    cv->alwaysOpen = open;
    if (open) {
        cv->sheetIsAlways = YES;
        [cv->alwaysPop resetForOpenWithState:cv->alwaysState];
        if (cv->undoWindowMs > 0) [self holdUndo:YES at:now];
        [self installEscMonitors];
    } else {
        resShownAt = hoverLeftAt = now;
        if (cv->mode == AC_SENT && cv->undoWindowMs > 0 && !held) {
            [self holdUndo:NO at:now];
            if (![cv undoActiveAt:now]) cv->undoWindowMs = 0;
        }
        if (!cv->dropOpen) [self removeEscMonitors];
    }
    cv->alwaysPop->open.to = open ? 1.0 : 0.0;
    if (!anim) { cv->alwaysPop->open = hg_at(open ? 1.0 : 0.0); cv->alwaysPop->wait = 0.0; }
    [self relayoutCapsule:anim];
}
- (void)setDropOpen:(BOOL)open animate:(BOOL)anim {
    HexAnnotCapsuleView *cv = capView;
    if (!cv || cv->dropOpen == open || (open && (cv->mode != AC_SAVED || cv->picker->all.count == 0))) return;
    cv->dropOpen = open;
    cv->scrollBy = 0.0;
    if (open) { cv->sheetIsAlways = NO; [cv->picker resetForOpen]; }
    cv->picker->open.to = cv->picker->turn.to = open ? 1.0 : 0.0;
    if (!anim) cv->picker->open = cv->picker->turn = hg_at(open ? 1.0 : 0.0);
    if (open) [self installEscMonitors];
    else if (!cv->alwaysOpen) [self removeEscMonitors];
    [self relayoutCapsule:anim];
}

// ---- Result states ----
- (void)stopRecordingParts {
    if (active) [self endStroke];
    if (canvasOnly && recActive) annot_srfx_clear(120u);
    HexAnnotPanel *ink = canvasPanel;
    BOOL glows = recActive && !canvasOnly && annot_now_ms() - openedAt < ANNOT_GLOW_MS;
    BOOL lit = ink.isVisible && (strokes.count > 0 || glows);
    if (lit) [canvas displayIfNeeded]; // it fades as it is now, so nothing may be left to draw after this
    recActive = ptrArmed = ptrLaser = penToggle = holdDraw = NO;
    [self setPenCursor:NO force:NO];
    [self removeRecordingMonitors];
    canvas.ctrl = nil;
    canvasPanel = nil;
    canvas = nil;
    [strokes removeAllObjects];
    void (^close)(void) = ^{ ink.contentView = nil; [ink orderOut:nil]; [ink close]; };
    if (lit) {
        ink.ignoresMouseEvents = YES;
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
            ctx.duration = 0.12;
            ink.animator.alphaValue = 0.0;
        } completionHandler:close];
    } else if (ink) {
        close();
    }
    if (capView) capView->recLive = NO;
    [self syncPen];
}
// The thumbnail is decoded off the main thread; a full contact sheet would stall the morph it lands in. A state
// without one keeps the last, in case the state before comes back.
- (void)loadThumb:(NSString *)path {
    HexAnnotCapsuleView *cv = capView;
    BOOL had = cv->thumbSlot, same = [path isEqualToString:thumbPathCur];
    cv->thumbSlot = path.length > 0 && !(same && thumbGone);
    if (path.length == 0 || (same && (had || thumbGone))) return;
    if (!same || !cv->thumb) { // else it stays until the file has been read again
        cv->thumb = nil;
        cv->thumbIn = hg_at(0.0);
    }
    thumbPathCur = [path copy];
    thumbGone = NO;
    __weak HexAnnotController *ws = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        id img = annot_small_image(path, 240);
        dispatch_async(dispatch_get_main_queue(), ^{
            HexAnnotController *s = ws;
            if (!s || !s->capView || ![s->thumbPathCur isEqualToString:path]) return;
            s->thumbGone = img == nil;
            if (!img) {
                s->capView->thumbSlot = NO;
                [s relayoutCapsule:YES];
                return;
            }
            s->capView->thumb = img;
            s->capView->thumbIn.to = 1.0;
            HexAnnotGroup *g = [s->capView groupShowing:AC_HIT_THUMB];
            if (g) g->stale = YES;
            [s runFrames];
        });
    });
}
- (void)showResultKind:(NSInteger)kind title:(NSString *)title detail:(NSString *)detail thumbPath:(NSString *)thumbPath sessions:(NSString *)tsv {
    if (recActive) [self stopRecordingParts];
    BOOL fresh = capsulePanel == nil;
    [self buildCapsule];
    HexAnnotCapsuleView *cv = capView;
    uint64_t now = annot_now_ms();
    BOOL news = !dismissing && cv->mode == kind; // of the state on show, such as "Always" having been saved
    BOOL counting = news && kind == AC_SENT && [cv->title isEqualToString:title] && [cv undoActiveAt:now];
    if (!news) {
        copiedUntil = 0;
        cv->copied = NO;
        cv->pressed = AC_HIT_NONE;
    }
    dismissing = NO;
    localProcessing = NO;
    resShownAt = hoverLeftAt = now;
    cv->mode = kind;
    cv->title = title;
    cv->detail = detail;
    cv->confirmDiscard = NO;
    [self loadThumb:thumbPath];
    HexAnnotParsedSessions *parsed = annot_parse_sessions_tsv(tsv);
    if (kind == AC_SAVED) { // any other state leaves the list alone, so a closing picker keeps its rows
        cv->picker->all = parsed->rows;
        cv->picker->scope = parsed->scope;
        cv->picker->scopeKind = parsed->scopeKind;
        [cv->picker refilter];
    } else if (kind == AC_SENT) {
        [cv->alwaysPop loadFromParsed:parsed];
    }
    cv->alwaysState = kind == AC_SENT ? parsed->alwaysState : 0;
    if (!counting) { // an Undo already running down keeps its place, and its pause
        cv->undoWindowMs = kind == AC_SENT ? parsed->undoMs : 0;
        cv->undoUntilMs = now + cv->undoWindowMs;
        undoLimit = cv->undoUntilMs + AC_UNDO_STRETCH_MS;
        cv->undoHeld = held = NO;
        restAt = NSEvent.mouseLocation;
    }
    if (cv->dropOpen && (kind != AC_SAVED || cv->picker->all.count == 0)) [self setDropOpen:NO animate:YES];
    if (cv->alwaysOpen && (kind != AC_SENT || cv->alwaysState <= 0 || cv->alwaysPop->scopes.count == 0)) [self setAlwaysOpen:NO animate:YES];
    if (kind == AC_SENT && cv->alwaysState > 0) { // once the morph into this has landed
        __weak HexAnnotCapsuleView *view = cv;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.6 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
            HexAnnotCapsuleView *v = view;
            if (v && v->mode == AC_SENT && !v->alwaysOpen) [v->alwaysPop warmIcons:v->dpp];
        });
    }
    ac_stage_enter(&cv->stage);
    turnAt = now;
    [self relayoutCapsule:!fresh];
    [capsulePanel orderFrontRegardless];
    [self runFrames];
}
- (void)showLocalProcessing {
    [self showResultKind:AC_PROCESSING title:@"Processing\u2026" detail:@"" thumbPath:@"" sessions:@""];
    localProcessing = YES;
    [self armDeadline];
}
- (void)dismissResult:(BOOL)emit {
    if (emit) annot_push_result_action(ANNOT_ACT_DISMISS);
    if (dismissing || !capsulePanel) return;
    [self setDropOpen:NO animate:YES];
    [self setAlwaysOpen:NO animate:YES];
    dismissing = YES;
    turnAt = annot_now_ms();
    capsulePanel.ignoresMouseEvents = YES;
    [capView clear];
    ac_stage_leave(&capView->stage);
    [self runFrames];
    [self armDeadline];
}
// Ends any recording and lets the capsule leave on its own spring. `selfHold` keeps a controller that
// has already been replaced alive until it is off screen.
- (void)leave {
    [self stopRecordingParts];
    openSeq = 0;
    if (!capsulePanel) { [self finishLeaving]; return; }
    if (g_annot_ctrl != self) selfHold = self;
    [self dismissResult:NO];
}
- (void)finishLeaving {
    selfHold = self; // clearing the global may drop the last reference
    if (g_annot_ctrl == self) g_annot_ctrl = nil;
    [self teardown];
    selfHold = nil;
}
- (void)teardown {
    [self stopRecordingParts];
    openSeq = 0;
    active = nil;
    [link invalidate];
    link = nil;
    pace = AC_FRAMES_NONE;
    [deadline invalidate];
    deadline = nil;
    deadlineAt = 0;
    [self removeEscMonitors];
    if (mouseLocal) { [NSEvent removeMonitor:mouseLocal]; mouseLocal = nil; }
    if (mouseGlobal) { [NSEvent removeMonitor:mouseGlobal]; mouseGlobal = nil; }
    capView.host = nil;
    HexAnnotPanel *p = capsulePanel;
    capsulePanel = nil;
    capView = nil;
    p.contentView = nil;
    [p orderOut:nil];
    [p close];
    dismissing = NO;
}
@end