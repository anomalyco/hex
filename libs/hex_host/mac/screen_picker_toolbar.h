// The screen picker's toolbar: one pill of the shared glass (hex_glass_kit.h) with what to capture, what a
// recording listens to, and a way out. The mode in use sits on a lighter pill that slides to the next one.
//   - Buttons are real NSButtons, so VoiceOver and keyboard access find them; only their drawing is ours.
//   - The modes never move. What recording adds comes in at the right and the glass springs out to hold it.
#ifndef HEX_SCREEN_PICKER_TOOLBAR_H
#define HEX_SCREEN_PICKER_TOOLBAR_H

#import "hex_glass_kit.h"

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
    NSArray<HexPickerButton *> *modes, *extras; // extras: microphone, system audio and full screen, for Record
    HexPickerButton *cancel;
    NSArray<CALayer *> *seams;
    CALayer *pill;
    HgTrack width;
    CADisplayLink *link;
    double last;
    uint64_t shown;
}
- (instancetype)initOn:(NSView *)host target:(id)target modeAction:(SEL)mode mic:(SEL)mic audio:(SEL)audio start:(SEL)start cancel:(SEL)cancel;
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
    cancel = [self button:@"Cancel" symbol:@"xmark" target:t action:stop tag:0];
    cancel->lone = YES;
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
- (void)place {
    NSRect hb = glass.view.superview.bounds;
    CGFloat still = [self run:modes from:HG_INSET] + 13.0 + HG_BTN + HG_INSET; // centred as if nothing were added
    NSRect r = NSMakeRect(floor((NSWidth(hb) - still) * 0.5), NSHeight(hb) - 64.0 - HG_PILL_H, width.x, HG_PILL_H);
    r.origin.x = MAX(8.0, MIN(r.origin.x, NSWidth(hb) - width.to - 8.0));
    hg_quiet(^{
        hg_glass_place(&self->glass, r, HG_PILL_R);
        self->cancel.frame = NSMakeRect(NSWidth(r) - HG_INSET - HG_BTN, HG_INSET, HG_BTN, HG_BTN);
        [self seam:1 at:NSMinX(self->cancel.frame) - 7.0 shown:YES];
    });
}
- (void)showMode:(uint64_t)mode mic:(BOOL)mic audio:(BOOL)audio {
    BOOL first = shown == UINT64_MAX, rec = mode == 3, still = first || hg_reduce_motion();
    extras[0]->on = mic;
    extras[1]->on = audio;
    for (HexPickerButton *b in extras) b.needsDisplay = YES;
    if (mode == shown || mode >= modes.count) return;
    shown = mode;
    CGFloat x = [self run:modes from:HG_INSET];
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
    width.to = (rec ? NSMaxX(extras.lastObject.frame) : x) + 13.0 + HG_BTN + HG_INSET;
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

#endif
