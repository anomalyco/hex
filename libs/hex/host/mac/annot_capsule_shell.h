// The Annotate island's glass, from the shared kit, moved once per frame by the island's springs.
//   - `ink` is the layer everything on the island is drawn into, clipped to its shape. It lives inside the
//     glass's own content view, so the system lights the material around it.
//   - The light on the rim is hex_glass_rim.h's, between the smoke in the glass and what is written on it.
//   - On macOS 26 and later the shadow is the glass's. Before that, and for tests and pictures taken without a
//     window, the shell has a soft one cut out in the middle. Without a GPU it has a plain hairline too.
#ifndef HEX_ANNOT_CAPSULE_SHELL_H
#define HEX_ANNOT_CAPSULE_SHELL_H

#import "annot_capsule_draw.h"
#import "hex_glass_rim.h"

static const CGFloat AC_SHADOW_REACH = 40.0;
// A tall sheet is all small text, so it takes on a little more smoke as it grows, the way thicker glass would.
static const CGFloat AC_PLAIN_TINT = 0.80, AC_DEEP_TINT = 0.22;

// Only the shadow of `r`: the shape itself is drawn far off to the side. Shadows are set in pixels, y up.
static inline void ac_cast(CGContextRef ctx, CGRect r, CGFloat dpp, CGFloat dy, CGFloat soft, CGFloat a) {
    const CGFloat away = 1000.0;
    CGContextSaveGState(ctx);
    CGContextSetShadowWithColor(ctx, CGSizeMake(away * dpp, -dy * dpp), soft * dpp, hg_black(a).CGColor);
    hg_fill(ctx, CGRectOffset(r, -away, 0.0), AC_R, hg_black(1.0));
    CGContextRestoreGState(ctx);
}
// The shadow of the smallest island there is, round as a coin. Its middle point stretches: Core Animation
// gives up on corners that don't fit, so they stop half a point short of meeting.
static inline CGImageRef ac_shadow_image(CGFloat dpp) CF_RETURNS_RETAINED;
static inline CGImageRef ac_shadow_image(CGFloat dpp) {
    const CGFloat side = 2.0 * (AC_R + AC_SHADOW_REACH);
    CGRect box = CGRectMake(0.0, 0.0, side, side), shape = CGRectInset(box, AC_SHADOW_REACH, AC_SHADOW_REACH);
    return ac_plate(&box, dpp, 0.0, ^(CGContextRef c) {
        ac_cast(c, shape, dpp, 9.0, 24.0, 0.40); // the air under it
        ac_cast(c, shape, dpp, 1.0, 3.6, 0.34);  // and where it almost touches
        CGContextSetBlendMode(c, kCGBlendModeClear);
        hg_fill(c, CGRectInset(shape, 1.0, 1.0), AC_R - 1.0, hg_black(1.0));
    });
}

// What is on the glass is laid out from its top edge, y down.
@interface HexAnnotGround : NSView @end
@implementation HexAnnotGround
- (BOOL)isFlipped { return YES; }
@end

@interface HexAnnotShell : NSObject {
@public
    CALayer *ink;
    HgGlass glass; // `view` is nil when the shell is plain smoke
    CALayer *shadow, *line;
    CAGradientLayer *rim;     // the plain hairline
    HexGlassRim *metalRim;    // the light that takes its place. It draws only in a window
    HexGlassRimState light;   // where that light is
    CGFloat bead;             // how far its corners have gone from the island's to a drop's
    CGFloat radius, dpp, smoke, base; // `smoke` is what is laid over the glass, `base` what it starts from
}
- (instancetype)initOn:(NSView *)host;
- (void)useGlass:(BOOL)liquidOK on:(NSView *)host;
- (void)moveTo:(NSRect)r scale:(CGFloat)k alpha:(CGFloat)a dpp:(CGFloat)scale;
@end

@implementation HexAnnotShell
- (instancetype)initOn:(NSView *)host {
    self = [super init];
    if (!self) return nil;
    shadow = hg_still([CALayer layer]);
    ink = hg_still([CALayer layer]);
    rim = hg_still([CAGradientLayer layer]);
    line = hg_still([CALayer layer]);
    const CGFloat side = 2.0 * (AC_R + AC_SHADOW_REACH), at = (side - 1.0) * 0.5 / side;
    shadow.contentsCenter = CGRectMake(at, at, 1.0 / side, 1.0 / side);
    ink.masksToBounds = YES;
    ink.cornerCurve = line.cornerCurve = kCACornerCurveContinuous;
    base = AC_PLAIN_TINT;
    smoke = -1.0;
    line.borderColor = NSColor.blackColor.CGColor;
    rim.mask = line;
    rim.colors = @[ (__bridge id)hg_white(0.54).CGColor, (__bridge id)hg_white(0.18).CGColor, (__bridge id)hg_white(0.12).CGColor, (__bridge id)hg_white(0.24).CGColor ];
    // The glass is the host's subview, so its neighbours say which side of it they are on.
    shadow.zPosition = -1.0;
    ink.zPosition = 1.0;
    rim.zPosition = 2.0;
    for (CALayer *l in @[ shadow, ink, rim ]) [host.layer addSublayer:l];
    return self;
}
- (void)useGlass:(BOOL)liquidOK on:(NSView *)host {
    if (glass.view) return;
    HexAnnotGround *ground = [[HexAnnotGround alloc] initWithFrame:NSZeroRect];
    glass = hg_glass_make(liquidOK, HG_CLEAR, HG_TINT_PILL, YES, ground);
    base = glass.liquid ? 0.0 : HG_TINT_BLUR;
    if (glass.liquid) {
        [shadow removeFromSuperlayer];
        [rim removeFromSuperlayer];
    } else { // the shell's own hairline and shadow scale and fade with the island
        ground.layer.backgroundColor = nil;
        ground.layer.borderWidth = 0.0;
        glass.shade = nil;
        ink.cornerCurve = line.cornerCurve = kCACornerCurveCircular; // as its mask is
    }
    metalRim = [HexGlassRim make];
    if (metalRim) { // one rim, not two
        [rim removeFromSuperlayer];
        ground.layer.borderWidth = 0.0;
        [ground.layer addSublayer:metalRim.layer];
        ink.backgroundColor = nil; // and the smoke goes under it
        smoke = -1.0;
    }
    [ground.layer addSublayer:ink];
    glass.view.hidden = YES;
    radius = 0.0;
    [host addSubview:glass.view];
}
- (void)moveTo:(NSRect)r scale:(CGFloat)k alpha:(CGFloat)a dpp:(CGFloat)scale {
    k = fmax(k, 0.01);
    CGFloat w = r.size.width, h = r.size.height, tight = fmin(w, h) * 0.5, rad = fmin(AC_R * k, tight);
    rad += (fmin(AC_DROP_R * k, tight) - rad) * hg_unit(bead);
    NSView *v = glass.view;
    // Glass that is faded, or hidden and shown, loses what is behind it until it is whole again. So its window
    // fades instead, and the glass in it is always at full strength.
    NSWindow *win = v.window;
    if (win) {
        if (win.alphaValue != a) win.alphaValue = a;
        a = 1.0;
    }
    BOOL off = a <= 0.004 || w < 2.0 || h < 2.0;
    if (scale != dpp) {
        dpp = scale;
        line.borderWidth = fmax(1.0, round(0.5 * dpp)) / dpp; // whole pixels, or it is thicker round the corners
        shadow.contents = (__bridge_transfer id)ac_shadow_image(dpp);
        shadow.contentsScale = dpp;
    }
    radius = rad;
    if (v) {
        hg_glass_place(&glass, r, rad);
        if (glass.liquid) [v layoutSubtreeIfNeeded]; // its own layers move now, with what is on it
        // The glass starts clipping what is in it when it is first laid out. `ink` clips itself, and the light ends
        // in a soft edge of its own that a second one would thin.
        if (metalRim && glass.content.clipsToBounds) glass.content.clipsToBounds = NO;
        if (v.alphaValue != a) v.alphaValue = a;
        if (v.hidden != off) v.hidden = off;
    }
    ink.frame = v ? CGRectMake(0.0, 0.0, w, h) : r;
    rim.frame = r;
    line.frame = CGRectMake(0.0, 0.0, w, h);
    CGFloat tint = base + (1.0 - base) * AC_DEEP_TINT * hg_ease((h / k - AC_H) / 160.0);
    CALayer *under = metalRim ? glass.content.layer : ink; // the light shines over the smoke, not through it
    if (tint != smoke) under.backgroundColor = hg_rgba(HG_SMOKE, tint).CGColor;
    smoke = tint;
    ink.cornerRadius = line.cornerRadius = rad;
    CGFloat lip = h > 1.0 ? fmin(0.5, 22.0 * k / h) : 0.5; // the light on either lip is as deep on a tall sheet as on the pill
    rim.locations = @[ @0.0, @(lip), @(1.0 - lip), @1.0 ];
    shadow.bounds = CGRectMake(0.0, 0.0, w / k + 2.0 * AC_SHADOW_REACH, h / k + 2.0 * AC_SHADOW_REACH);
    shadow.position = CGPointMake(NSMidX(r), NSMidY(r));
    shadow.affineTransform = CGAffineTransformMakeScale(k, k);
    rim.opacity = shadow.opacity = off ? 0.0f : (float)a;
    ink.opacity = v ? 1.0f : rim.opacity;
    light.width = (float)w;
    light.height = (float)h;
    light.radius = (float)rad;
    light.dpp = (float)dpp;
    if (off || !win) [metalRim hide];
    else [metalRim show:light at:CGPointZero];
}
@end

#endif