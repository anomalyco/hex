// The Paste Picker's stage: the shared glass (hex_glass_kit.h) with a wash for its small text, room round it for a
// shadow, and the spring entrance / fast exit.
#pragma once

#import "hex_glass_kit.h"

static const CGFloat PP_OUT_X = 40.0;
static const CGFloat PP_OUT_TOP = 30.0;
static const CGFloat PP_OUT_BOT = 52.0;

// Rows of small text over any wallpaper need more smoke than a toolbar does. Most of it is in the glass, where the
// highlights stay on top of it. The wash is what keeps text legible if the glass lets a white wallpaper through.
static const CGFloat PP_TINT_A = 0.66;
static const CGFloat PP_WASH_A = 0.26;
static const CGFloat PP_FALLBACK_WASH_A = 0.68;

static inline void pp_fill(NSRect r, CGFloat rad, NSColor *c) { hg_fill(NSGraphicsContext.currentContext.CGContext, r, rad, c); }
static inline void pp_stroke(NSRect r, CGFloat rad, CGFloat lw, NSColor *c) { hg_stroke(NSGraphicsContext.currentContext.CGContext, r, rad, lw, c); }
/// Fades a scroll view's content out at its edges: `clear` points fully hidden at
/// the top (under a pinned header), then a `top` ramp, and a `bot` ramp at the end.
/// The glass has no opaque body to hide rows behind, so the content itself fades.
static inline void pp_edge_fade(NSScrollView *sv, CGFloat clear, CGFloat top, CGFloat bot) {
    CALayer *l = sv.layer;
    CGFloat h = NSHeight(sv.bounds);
    if (!l || h <= 1.0) return;
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    CAGradientLayer *m = (CAGradientLayer *)l.mask;
    if (!m) {
        m = [CAGradientLayer layer];
        id off = (id)[NSColor clearColor].CGColor, on = (id)[NSColor blackColor].CGColor;
        m.colors = @[off, off, on, on, off];
        l.mask = m;
    }
    BOOL down = l.contentsAreFlipped;
    m.frame = l.bounds;
    m.startPoint = CGPointMake(0.5, down ? 0.0 : 1.0);
    m.endPoint = CGPointMake(0.5, down ? 1.0 : 0.0);
    // A first stop above the edge keeps the top row solid when nothing is hidden.
    m.locations = @[@(-1.0), @(clear > 0.0 || top > 0.0 ? clear / h : -1.0), @((clear + top) / h), @(1.0 - bot / h), @1.0];
    [CATransaction commit];
}

/// Non-flipped transparent stage hosting the glass and card.
@interface HexPPStage : NSView
@property (nonatomic, strong, readonly) NSView *shell, *backing, *rim;
@property (nonatomic, copy) void (^onOutsideClick)(void);
- (instancetype)initWithCard:(NSView *)card radius:(CGFloat)radius glass:(BOOL)glass;
- (void)animateOpen;
- (void)animateOpen:(BOOL)reduceMotion;
- (void)animateClose:(void (^)(void))completion;
- (void)resetTransform;
@end

@implementation HexPPStage {
    HgGlass _glass;
    NSView *_card;
    CGSize _cardSize;
}

- (instancetype)initWithCard:(NSView *)card radius:(CGFloat)radius glass:(BOOL)glass {
    CGSize sz = card.frame.size;
    NSRect outer = NSMakeRect(0, 0, sz.width + PP_OUT_X * 2.0, sz.height + PP_OUT_TOP + PP_OUT_BOT);
    if (!(self = [super initWithFrame:outer])) return nil;
    _cardSize = sz;
    _card = card;
    self.wantsLayer = YES;
    self.layer.masksToBounds = NO;

    NSRect cb = NSMakeRect(0, 0, sz.width, sz.height);
    _shell = [[NSView alloc] initWithFrame:NSMakeRect(PP_OUT_X, PP_OUT_BOT, sz.width, sz.height)];
    _shell.wantsLayer = YES;
    _shell.layer.masksToBounds = NO;

    _glass = hg_glass_make(glass, HG_FROSTED, PP_TINT_A, YES, nil);
    _backing = _glass.view;
    _rim = _glass.content;
    _backing.wantsLayer = YES;
    _rim.layer.backgroundColor = hg_rgba(HG_SMOKE, _glass.liquid ? PP_WASH_A : PP_FALLBACK_WASH_A).CGColor;
    card.frame = cb;
    [_shell addSubview:_backing];
    hg_glass_place(&_glass, cb, radius);
    [_shell addSubview:card];
    [self addSubview:_shell];
    return self;
}
- (BOOL)isFlipped { return NO; }
- (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }

- (void)mouseDown:(NSEvent *)e {
    NSPoint p = [self convertPoint:e.locationInWindow fromView:nil];
    if (!NSPointInRect(p, _shell.frame) && _onOutsideClick) {
        _onOutsideClick();
        return;
    }
    [super mouseDown:e];
}

/// Fade these one by one: an opacity on their shared parent would flatten the
/// glass into an offscreen group and cut it off from the desktop behind it.
- (NSArray<CALayer *> *)fadeLayers {
    NSMutableArray<CALayer *> *out = [NSMutableArray array];
    if (_glass.shade) [out addObject:_glass.shade];
    if (_backing.layer) [out addObject:_backing.layer];
    if (_card.layer) [out addObject:_card.layer];
    return out;
}

- (void)resetTransform {
    [_shell.layer removeAnimationForKey:@"pp_move"];
    for (CALayer *l in [self fadeLayers]) [l removeAnimationForKey:@"pp_fade"];
}

- (void)fadeFrom:(float)from to:(float)to duration:(CFTimeInterval)dur hold:(BOOL)hold {
    for (CALayer *l in [self fadeLayers]) {
        CABasicAnimation *op = [CABasicAnimation animationWithKeyPath:@"opacity"];
        op.fromValue = @(from);
        op.toValue = @(to);
        op.duration = dur;
        op.timingFunction = [CAMediaTimingFunction functionWithName:hold ? kCAMediaTimingFunctionEaseIn : kCAMediaTimingFunctionEaseOut];
        if (hold) { op.fillMode = kCAFillModeForwards; op.removedOnCompletion = NO; }
        [l addAnimation:op forKey:@"pp_fade"];
    }
}

- (void)animateOpen { [self animateOpen:hg_reduce_motion()]; }

- (void)animateOpen:(BOOL)reduceMotion {
    [self resetTransform];
    [self fadeFrom:0.0f to:1.0f duration:0.12 hold:NO];
    if (reduceMotion) return;
    CASpringAnimation *sp = hg_spring_to(@"transform", (HgCurve){ 0.25, 0.20 }, [NSValue valueWithCATransform3D:hg_scale_about(_cardSize, 0.95, -8.0)], [NSValue valueWithCATransform3D:CATransform3DIdentity]);
    [_shell.layer addAnimation:sp forKey:@"pp_move"];
}

- (void)animateClose:(void (^)(void))completion {
    // Start from what is on screen, so closing mid-entrance never jumps.
    CATransform3D from = _shell.layer.presentationLayer ? _shell.layer.presentationLayer.transform : CATransform3DIdentity;
    float alpha = _card.layer.presentationLayer ? _card.layer.presentationLayer.opacity : 1.0f;
    [CATransaction begin];
    [CATransaction setCompletionBlock:completion];
    [self resetTransform];
    [self fadeFrom:alpha to:0.0f duration:0.09 hold:YES];
    if (!hg_reduce_motion()) {
        CABasicAnimation *sc = [CABasicAnimation animationWithKeyPath:@"transform"];
        sc.fromValue = [NSValue valueWithCATransform3D:from];
        sc.toValue = [NSValue valueWithCATransform3D:hg_scale_about(_cardSize, 0.98, 0.0)];
        sc.duration = 0.09;
        sc.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseIn];
        sc.fillMode = kCAFillModeForwards;
        sc.removedOnCompletion = NO;
        [_shell.layer addAnimation:sc forKey:@"pp_move"];
    }
    [CATransaction commit];
}

@end