// The screen picker's toolbar: one pill of the shared glass (hex_glass_kit.h) with what to capture, what a
// recording listens to, and a way out. The mode in use sits on a lighter pill that slides to the next one.
//   - Buttons are real NSButtons, so VoiceOver and keyboard access find them; only their drawing is ours.
//   - The modes never move. What recording adds comes in at the right and the glass springs out to hold it.
#ifndef HEX_SCREEN_PICKER_TOOLBAR_H
#define HEX_SCREEN_PICKER_TOOLBAR_H

#import "hex_glass_kit.h"
#import "screen_picker_geom.h"

static const CGFloat HEX_PK_GRIP_W = 14.0;
static const CGFloat HEX_PK_DRAG_SLOP = 3.0;

@class HexPickerBar;

@interface HexPickerDragView : NSView {
@public
    __weak HexPickerBar *bar;
    BOOL showGrip, dragging, moved;
    NSPoint startScreen, startOrigin;
}
@end

@interface HexPickerButton : NSButton {
@public
    NSString *symbol, *offSymbol; // `offSymbol` while `on` is NO, for a switch
    int kind;
    BOOL on, lone, over, down;    // lone: a symbol with no words
    NSTrackingArea *area;
}
@end
@implementation HexPickerButton
- (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }
- (BOOL)allowsVibrancy { return NO; } // or the glass recolours the red button and the text
- (void)resetCursorRects { [self addCursorRect:self.bounds cursor:[NSCursor arrowCursor]]; }
// A symbol sits on the centre of the capsule's end cap, so it is as far from the curve as from the top and bottom.
// The words start a symbol's half-width and a 7 pt gap past it, and end 14 pt from the far end: 10.5 of padding
// and the 3.5 the curve takes back (r x (1 - pi/4)), so both ends look equally roomy.
static const CGFloat HEX_PK_ICON_X = HG_BTN * 0.5, HEX_PK_TEXT_X = HEX_PK_ICON_X + 9.0 + 7.0, HEX_PK_TRAIL = 14.0;
- (CGFloat)fit { return lone ? HG_BTN : HEX_PK_TEXT_X + hg_text_w(self.title, HG_F_BODY) + HEX_PK_TRAIL; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (area) [self removeTrackingArea:area];
    area = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect owner:self userInfo:nil];
    [self addTrackingArea:area];
}
- (void)mouseEntered:(NSEvent *)e { (void)e; over = YES; self.needsDisplay = YES; }
- (void)mouseExited:(NSEvent *)e { (void)e; over = NO; self.needsDisplay = YES; }
- (void)highlight:(BOOL)flag {
    [super highlight:flag];
    if (flag == down) return;
    down = flag;
    hg_sink(self, flag);
    self.needsDisplay = YES;
}
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    NSRect r = self.bounds;
    CGFloat mid = NSMidY(r);
    HgTouch at = { over ? 1.0 : 0.0, down ? 1.0 : 0.0, 0.0 };
    BOOL off = offSymbol != nil && !on;
    if (kind != HG_QUIET || !on) hg_draw_control(ctx, r, HG_BTN * 0.5, kind, at, YES); // the sliding pill is under the one in use
    NSColor *ink = hg_control_ink(kind, (HgTouch){ at.hover, at.press, on ? 1.0 : 0.0 }, off || lone, YES);
    hg_draw_symbol(ctx, off ? offSymbol : symbol, lone ? 11.5 : 13.0, lone ? NSFontWeightSemibold : NSFontWeightMedium, lone ? NSMidX(r) : HEX_PK_ICON_X, mid, ink);
    if (!lone) hg_text(ctx, self.title, HG_F_BODY, HEX_PK_TEXT_X, mid, NSWidth(r) - HEX_PK_TEXT_X, -1, ink);
}
@end

@interface HexPickerBar : NSObject {
@public
    HgGlass glass;
    HexPickerDragView *dragView;
    NSArray<HexPickerButton *> *modes, *extras; // extras: microphone, system audio and full screen, for Record
    HexPickerButton *timer, *options, *cancel;
    NSArray<CALayer *> *seams;
    CALayer *pill;
    HgTrack width;
    CADisplayLink *link;
    double last;
    uint64_t shown;
    uint64_t posKind;
    double posX, posY;
    NSRect visibleRect; // host-local AppKit coords; empty falls back to superview.bounds
    BOOL showTimer, showOptions, showGrip;
    uint64_t defaultTimer, shotTimer;
    void (^onMove)(double nx, double ny);
}
- (instancetype)initOn:(NSView *)host target:(id)target modeAction:(SEL)mode mic:(SEL)mic audio:(SEL)audio start:(SEL)start cancel:(SEL)cancel;
- (void)setTimerTarget:(id)target action:(SEL)action;
- (void)setDefaultTimer:(uint64_t)seconds;
- (void)setOptionsTarget:(id)target action:(SEL)action;
- (void)setShotTimer:(uint64_t)seconds;
- (void)setVisibleRect:(NSRect)vis;
- (void)setPositionKind:(uint64_t)kind normX:(double)nx normY:(double)ny;
- (void)setMovableWithHandler:(void (^)(double nx, double ny))handler;
- (void)dragToOrigin:(NSPoint)origin commit:(BOOL)commit;
- (void)showMode:(uint64_t)mode mic:(BOOL)mic audio:(BOOL)audio;
- (void)overPicture:(BOOL)frozen;
- (void)enter;
- (void)drop;
@end

@implementation HexPickerBar
- (HexPickerButton *)button:(NSString *)title symbol:(NSString *)symbol target:(id)t action:(SEL)a tag:(NSInteger)tag {
    HexPickerButton *b = [[HexPickerButton alloc] initWithFrame:NSZeroRect];
    b->symbol = symbol;
    b.title = title;
    b.target = t;
    b.action = a;
    b.tag = tag;
    b.bordered = NO;
    b.focusRingType = NSFocusRingTypeNone;
    [b setButtonType:NSButtonTypeMomentaryChange];
    b.wantsLayer = YES;
    b.accessibilityLabel = title;
    b.toolTip = title;
    [glass.content addSubview:b];
    return b;
}
- (instancetype)initOn:(NSView *)host target:(id)t modeAction:(SEL)mode mic:(SEL)mic audio:(SEL)audio start:(SEL)start cancel:(SEL)stop {
    if (!(self = [super init])) return nil;
    glass = hg_glass(HG_CLEAR, HG_TINT_PILL, YES, nil);
    dragView = [[HexPickerDragView alloc] initWithFrame:glass.content.bounds];
    dragView->bar = self;
    dragView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [glass.content addSubview:dragView];
    pill = hg_still([CALayer layer]);
    pill.backgroundColor = hg_white(HG_ON).CGColor;
    pill.cornerRadius = HG_BTN * 0.5;
    [glass.content.layer addSublayer:pill];
    NSArray<NSString *> *titles = @[ @"Area", @"Window", @"Screen", @"Record", @"Text" ];
    NSArray<NSString *> *symbols = @[ @"rectangle.dashed", @"macwindow", @"display", @"record.circle", @"text.viewfinder" ];
    NSMutableArray *all = [NSMutableArray array];
    for (NSUInteger i = 0; i < titles.count; i++) [all addObject:[self button:titles[i] symbol:symbols[i] target:t action:mode tag:(NSInteger)i]];
    modes = all;
    HexPickerButton *m = [self button:@"Mic" symbol:@"mic.fill" target:t action:mic tag:0], *a = [self button:@"Audio" symbol:@"speaker.wave.2.fill" target:t action:audio tag:0];
    m->offSymbol = @"mic.slash.fill";
    a->offSymbol = @"speaker.slash.fill";
    HexPickerButton *go = [self button:@"Full Screen" symbol:@"record.circle.fill|record.circle" target:t action:start tag:0];
    go->kind = HG_STOP;
    extras = @[ m, a, go ];
    timer = [self button:@"2s" symbol:@"timer" target:nil action:NULL tag:0];
    timer.hidden = YES;
    options = [self button:@"Options" symbol:@"slider.horizontal.3" target:nil action:NULL tag:0];
    options->lone = YES;
    options.hidden = YES;
    cancel = [self button:@"Cancel" symbol:@"xmark" target:t action:stop tag:0];
    cancel->lone = YES;
    posKind = HEX_PICKER_POS_TOP;
    posX = 0.5;
    posY = 0.5;
    visibleRect = NSZeroRect;
    NSMutableArray *lines = [NSMutableArray array];
    for (int i = 0; i < 2; i++) {
        CALayer *l = hg_still([CALayer layer]);
        l.backgroundColor = hg_white(HG_HAIR + 0.04).CGColor;
        [glass.content.layer addSublayer:l];
        [lines addObject:l];
    }
    seams = lines;
    shown = UINT64_MAX;
    [host addSubview:glass.view];
    return self;
}
- (CGFloat)run:(NSArray<HexPickerButton *> *)row from:(CGFloat)x {
    for (HexPickerButton *b in row) {
        CGFloat w = [b fit];
        NSRect r = NSMakeRect(x, HG_INSET, w, HG_BTN);
        if (!NSEqualRects(b.frame, r)) b.frame = r;
        x += w + 2.0;
    }
    return x - 2.0;
}
- (void)seam:(NSUInteger)i at:(CGFloat)x shown:(BOOL)on {
    seams[i].frame = CGRectMake(x, (HG_PILL_H - 18.0) * 0.5, 0.5, 18.0);
    seams[i].hidden = !on;
}
- (CGFloat)leadX { return HG_INSET + (showGrip ? HEX_PK_GRIP_W : 0.0); }
- (BOOL)timerVisible { return showTimer && defaultTimer > 0 && shown <= 2; }
- (CGFloat)trailWidth {
    CGFloat tmr = [self timerVisible] ? ([timer fit] + 2.0) : 0.0;
    CGFloat opt = showOptions ? ([options fit] + 2.0) : 0.0;
    return 13.0 + tmr + opt + HG_BTN + HG_INSET;
}
- (NSRect)effectiveVisibleRect {
    NSRect hb = glass.view.superview.bounds;
    if (NSIsEmptyRect(visibleRect)) return hb;
    NSRect inter = NSIntersectionRect(hb, visibleRect);
    return NSIsEmptyRect(inter) ? hb : inter;
}
- (void)place {
    NSRect hb = glass.view.superview.bounds;
    NSRect vis = [self effectiveVisibleRect];
    CGFloat still = [self run:modes from:[self leadX]] + [self trailWidth]; // centred as if nothing were added
    double ox = 0.0, oy = 0.0;
    CGFloat clampW = MAX(width.x, width.to);
    hex_picker_bar_resolve(posKind, posX, posY, still, clampW, HG_PILL_H, NSHeight(hb),
                           vis.origin.x, vis.origin.y, NSWidth(vis), NSHeight(vis),
                           HEX_PICKER_BAR_MARGIN, &ox, &oy);
    NSRect r = NSMakeRect((CGFloat)ox, (CGFloat)oy, width.x, HG_PILL_H);
    hg_quiet(^{
        hg_glass_place(&self->glass, r, HG_PILL_R);
        self->dragView.frame = self->glass.content.bounds;
        self->cancel.frame = NSMakeRect(NSWidth(r) - HG_INSET - HG_BTN, HG_INSET, HG_BTN, HG_BTN);
        CGFloat seamRight = NSMinX(self->cancel.frame);
        if (self->showOptions) {
            CGFloat ow = [self->options fit];
            self->options.frame = NSMakeRect(seamRight - 2.0 - ow, HG_INSET, ow, HG_BTN);
            seamRight = NSMinX(self->options.frame);
        }
        if ([self timerVisible]) {
            CGFloat tw = [self->timer fit];
            self->timer.frame = NSMakeRect(seamRight - 2.0 - tw, HG_INSET, tw, HG_BTN);
            seamRight = NSMinX(self->timer.frame);
        }
        [self seam:1 at:seamRight - 7.0 shown:YES];
    });
}
- (void)relayoutWidth:(BOOL)instant {
    if (shown == UINT64_MAX || shown >= modes.count) return;
    BOOL rec = shown == 3;
    CGFloat x = [self run:modes from:[self leadX]];
    [self run:extras from:x + 13.0];
    [self seam:0 at:x + 6.0 shown:rec];
    pill.frame = modes[(NSUInteger)shown].frame;
    width.to = (rec ? NSMaxX(extras.lastObject.frame) : x) + [self trailWidth];
    if (instant || hg_reduce_motion() || (!link && fabs(width.to - width.x) < 0.05)) width = hg_at(width.to);
    else [self run];
    [self place];
}
- (void)setOptionsTarget:(id)target action:(SEL)action {
    options.target = target;
    options.action = action;
    showOptions = (target != nil && action != NULL);
    options.hidden = !showOptions;
    [self relayoutWidth:YES];
}
- (void)syncTimerChrome {
    BOOL tv = [self timerVisible];
    timer.hidden = !tv;
    if (tv) {
        BOOL armed = (shotTimer > 0);
        uint64_t disp = armed ? shotTimer : defaultTimer;
        timer.title = [NSString stringWithFormat:@"%llus", (unsigned long long)disp];
        timer.accessibilityLabel = [NSString stringWithFormat:@"Timer %llu seconds", (unsigned long long)disp];
        timer.toolTip = armed
            ? [NSString stringWithFormat:@"Timer: %llu s (this shot)", (unsigned long long)disp]
            : [NSString stringWithFormat:@"Arm %llu s timer (this shot)", (unsigned long long)disp];
        timer.state = armed ? NSControlStateValueOn : NSControlStateValueOff;
        timer->lone = NO;
        timer->kind = armed ? HG_SOFT : HG_QUIET;
        timer->on = armed;
        timer.needsDisplay = YES;
    }
    BOOL badgeOpts = !tv && shotTimer > 0 && (shown == UINT64_MAX || shown <= 2);
    if (!badgeOpts) {
        options->symbol = @"slider.horizontal.3";
        options.title = @"Options";
        options.accessibilityLabel = @"Options";
        options.toolTip = @"Options";
        options->lone = YES;
        options->kind = HG_QUIET;
        options->on = NO;
    } else {
        NSString *lbl = [NSString stringWithFormat:@"%llus", (unsigned long long)shotTimer];
        options->symbol = @"timer";
        options.title = lbl;
        options.accessibilityLabel = [NSString stringWithFormat:@"Options, timer %llu seconds", (unsigned long long)shotTimer];
        options.toolTip = [NSString stringWithFormat:@"Timer: %llu s (this shot)", (unsigned long long)shotTimer];
        options->lone = NO;
        options->kind = HG_SOFT;
        options->on = YES;
    }
    options.needsDisplay = YES;
}
- (void)setTimerTarget:(id)target action:(SEL)action {
    timer.target = target;
    timer.action = action;
    showTimer = (target != nil && action != NULL);
    [self syncTimerChrome];
    [self relayoutWidth:YES];
}
- (void)setDefaultTimer:(uint64_t)seconds {
    uint64_t norm = (uint64_t)hex_picker_normalize_timer(seconds);
    if (defaultTimer == norm) return;
    defaultTimer = norm;
    [self syncTimerChrome];
    [self relayoutWidth:NO];
}
- (void)setShotTimer:(uint64_t)seconds {
    uint64_t norm = (uint64_t)hex_picker_normalize_timer(seconds);
    if (shotTimer == norm) return;
    shotTimer = norm;
    [self syncTimerChrome];
    [self relayoutWidth:NO];
}
- (void)setVisibleRect:(NSRect)vis {
    visibleRect = vis;
    if (shown != UINT64_MAX) [self place];
}
- (void)setPositionKind:(uint64_t)kind normX:(double)nx normY:(double)ny {
    posKind = kind <= HEX_PICKER_POS_CUSTOM ? kind : HEX_PICKER_POS_TOP;
    posX = isfinite(nx) ? hex_pg_clamp(nx, 0.0, 1.0) : 0.5;
    posY = isfinite(ny) ? hex_pg_clamp(ny, 0.0, 1.0) : 0.5;
    if (shown != UINT64_MAX) [self place];
}
- (void)setMovableWithHandler:(void (^)(double nx, double ny))handler {
    onMove = [handler copy];
    showGrip = (onMove != nil);
    dragView->showGrip = showGrip;
    dragView.needsDisplay = YES;
    [self relayoutWidth:YES];
}
- (void)dragToOrigin:(NSPoint)origin commit:(BOOL)commit {
    if (!glass.view.superview) return;
    NSRect vis = [self effectiveVisibleRect];
    CGFloat bw = MAX(width.x, width.to);
    double cx = 0.0, cy = 0.0, nx = 0.5, ny = 0.5;
    hex_picker_bar_clamp(origin.x, origin.y, bw, HG_PILL_H,
                         vis.origin.x, vis.origin.y, NSWidth(vis), NSHeight(vis),
                         HEX_PICKER_BAR_MARGIN, &cx, &cy);
    hex_picker_bar_to_norm(cx, cy, bw, HG_PILL_H,
                           vis.origin.x, vis.origin.y, NSWidth(vis), NSHeight(vis),
                           HEX_PICKER_BAR_MARGIN, &nx, &ny);
    posKind = HEX_PICKER_POS_CUSTOM;
    posX = nx;
    posY = ny;
    [self place];
    [glass.view.window invalidateCursorRectsForView:glass.view.superview];
    if (commit && onMove) onMove(nx, ny);
}
- (void)showMode:(uint64_t)mode mic:(BOOL)mic audio:(BOOL)audio {
    BOOL first = shown == UINT64_MAX, rec = mode == 3, still = first || hg_reduce_motion();
    extras[0]->on = mic;
    extras[1]->on = audio;
    for (HexPickerButton *b in extras) b.needsDisplay = YES;
    if (mode == shown || mode >= modes.count) return;
    shown = mode;
    [self syncTimerChrome];
    CGFloat x = [self run:modes from:[self leadX]];
    [self run:extras from:x + 13.0];
    [self seam:0 at:x + 6.0 shown:rec];
    for (HexPickerButton *b in extras) {
        BOOL was = b.hidden;
        b.hidden = !rec;
        if (rec && was && !still) hg_enter(b, 0.8, 0.0);
    }
    for (HexPickerButton *b in modes) { b->on = b.tag == (NSInteger)mode; b.needsDisplay = YES; }
    CGPoint from = pill.presentationLayer ? pill.presentationLayer.position : pill.position;
    CGFloat wide = pill.presentationLayer ? pill.presentationLayer.bounds.size.width : pill.bounds.size.width;
    pill.frame = modes[(NSUInteger)mode].frame;
    if (!still) {
        [pill addAnimation:hg_spring_to(@"position.x", HG_C_MOVE, @(from.x), @(pill.position.x)) forKey:@"x"];
        [pill addAnimation:hg_spring_to(@"bounds.size.width", HG_C_MOVE, @(wide), @(pill.bounds.size.width)) forKey:@"w"];
    }
    width.to = (rec ? NSMaxX(extras.lastObject.frame) : x) + [self trailWidth];
    if (still) width = hg_at(width.to);
    else [self run];
    [self place];
}
- (void)run {
    if (link) return;
    last = 0.0;
    link = [glass.view displayLinkWithTarget:self selector:@selector(tick:)];
    [link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
}
- (void)tick:(CADisplayLink *)l {
    double now = l.targetTimestamp, dt = last > 0.0 ? fmin(now - last, 0.05) : 1.0 / 120.0;
    last = now;
    if (!hg_step(&width, HG_C_MOVE, dt, 0.05)) [self drop];
    [self place];
    [glass.view.window invalidateCursorRectsForView:glass.view.superview];
}
// Before macOS 26 a blur has to be told whether what it covers is in this window or behind it.
- (void)overPicture:(BOOL)frozen {
    if (!glass.liquid) ((NSVisualEffectView *)glass.view).blendingMode = frozen ? NSVisualEffectBlendingModeWithinWindow : NSVisualEffectBlendingModeBehindWindow;
}
- (void)enter { hg_enter(glass.view, 0.92, 10.0); }
- (void)drop {
    [link invalidate];
    link = nil;
}
@end

@implementation HexPickerDragView
- (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }
- (BOOL)allowsVibrancy { return NO; }
- (void)resetCursorRects {
    NSCursor *c = showGrip ? [NSCursor openHandCursor] : [NSCursor arrowCursor];
    [self addCursorRect:self.bounds cursor:c];
}
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    if (!showGrip) return;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    if (!ctx) return;
    CGFloat midY = NSMidY(self.bounds);
    CGFloat x0 = HG_INSET + 4.0;
    CGContextSetFillColorWithColor(ctx, hg_white(0.32).CGColor);
    for (int col = 0; col < 2; col++) {
        for (int row = -1; row <= 1; row++) {
            CGContextFillEllipseInRect(ctx, CGRectMake(x0 + col * 4.0, midY + row * 4.0 - 1.0, 2.0, 2.0));
        }
    }
}
- (void)mouseDown:(NSEvent *)e {
    (void)e;
    HexPickerBar *b = bar;
    if (!b || !b->onMove) return;
    dragging = YES;
    moved = NO;
    startScreen = [NSEvent mouseLocation];
    startOrigin = b->glass.view.frame.origin;
    [[NSCursor closedHandCursor] set];
}
- (void)mouseDragged:(NSEvent *)e {
    (void)e;
    if (!dragging) return;
    HexPickerBar *b = bar;
    if (!b) return;
    NSPoint cur = [NSEvent mouseLocation];
    CGFloat dx = cur.x - startScreen.x, dy = cur.y - startScreen.y;
    if (!moved && hypot(dx, dy) < HEX_PK_DRAG_SLOP) return;
    moved = YES;
    [b dragToOrigin:NSMakePoint(startOrigin.x + dx, startOrigin.y + dy) commit:NO];
}
- (void)mouseUp:(NSEvent *)e {
    (void)e;
    if (!dragging) return;
    dragging = NO;
    HexPickerBar *b = bar;
    if (b && moved) {
        NSPoint cur = [NSEvent mouseLocation];
        [b dragToOrigin:NSMakePoint(startOrigin.x + (cur.x - startScreen.x),
                                    startOrigin.y + (cur.y - startScreen.y)) commit:YES];
    }
    moved = NO;
    [(showGrip ? [NSCursor openHandCursor] : [NSCursor arrowCursor]) set];
}
@end

#endif
