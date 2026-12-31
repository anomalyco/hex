// Glass over a view that draws itself. The view plans where each surface goes and what a click there does; this
// holds one real piece of glass for each and has the view draw on it.
// Objective-C names are global, so this is a template: each file that uses it names its own class first.
//   #define HG_PANES HexThingPanes
//   #include "hex_glass_panes.h"
#ifndef HG_PANES
#error "define HG_PANES as this file's own class name before including hex_glass_panes.h"
#endif
#import "hex_glass_kit.h"

#ifndef HEX_GLASS_PANES_H
#define HEX_GLASS_PANES_H
#define HG_PANE_JOIN(a, b) a##b
#define HG_PANE_NAME(a) HG_PANE_JOIN(a, One)
#define HG_PANE HG_PANE_NAME(HG_PANES)
enum { HG_PANES_MAX = 20 };
typedef struct { NSInteger style; CGFloat tint; } HgPaneSpec;
#endif

@interface HG_PANE : NSView {
@public
    void (^paint)(CGContextRef ctx);
    CGPoint at; // this pane's corner in the view under it, whose coordinates `paint` draws in
}
@end
@implementation HG_PANE
- (BOOL)isFlipped { return YES; }
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    if (!ctx || !paint) return;
    CGContextTranslateCTM(ctx, -at.x, -at.y);
    paint(ctx);
}
@end

@interface HG_PANES : NSView {
@public
    BOOL dark;
    int count;
    HgGlass glass[HG_PANES_MAX];
    HG_PANE *pane[HG_PANES_MAX];
    NSInteger shows[HG_PANES_MAX];
}
- (instancetype)initWithFrame:(NSRect)f dark:(BOOL)d count:(int)n specs:(const HgPaneSpec *)specs behind:(BOOL)behind paint:(void (^)(CGContextRef ctx, int which))paint;
- (void)place:(int)i at:(CGRect)r radius:(CGFloat)rad kind:(NSInteger)kind;
- (void)redraw;
- (void)redraw:(int)i in:(CGRect)r;
@end
@implementation HG_PANES
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)p { (void)p; return nil; } // the view under it takes every click
// `behind` is whether the glass looks through the window to the screen, which only an older blur has to be told.
- (instancetype)initWithFrame:(NSRect)f dark:(BOOL)d count:(int)n specs:(const HgPaneSpec *)specs behind:(BOOL)behind paint:(void (^)(CGContextRef ctx, int which))paint {
    if (!(self = [super initWithFrame:f])) return nil;
    self.wantsLayer = YES;
    self.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    dark = d;
    count = MIN(n, HG_PANES_MAX);
    for (int i = 0; i < count; i++) {
        glass[i] = hg_glass(specs[i].style, specs[i].tint, d, nil);
        if (!glass[i].liquid && !behind) ((NSVisualEffectView *)glass[i].view).blendingMode = NSVisualEffectBlendingModeWithinWindow;
        HG_PANE *p = pane[i] = [[HG_PANE alloc] initWithFrame:NSZeroRect];
        p->paint = ^(CGContextRef ctx) { paint(ctx, i); };
        p.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        [glass[i].content addSubview:p];
        glass[i].view.hidden = YES;
        [self addSubview:glass[i].view];
    }
    return self;
}
// An empty `r` takes the pane away. `kind` tells one thing shown here from the next, so that each grows into
// place as it opens and then holds still; 0 is for what is simply there.
- (void)place:(int)i at:(CGRect)r radius:(CGFloat)rad kind:(NSInteger)kind {
    if (i < 0 || i >= count) return;
    BOOL off = CGRectIsEmpty(r);
    if (glass[i].view.hidden != off) glass[i].view.hidden = off;
    glass[i].shade.hidden = off;
    if (off) { shows[i] = 0; return; }
    hg_quiet(^{ hg_glass_place(&self->glass[i], r, rad); });
    pane[i]->at = r.origin;
    if (kind && kind != shows[i]) hg_enter(glass[i].view, 0.94, 0.0);
    shows[i] = kind;
}
- (void)redraw {
    for (int i = 0; i < count; i++) if (!glass[i].view.hidden) pane[i].needsDisplay = YES;
}
- (void)redraw:(int)i in:(CGRect)r {
    if (i < 0 || i >= count) return;
    if (!glass[i].view.hidden) [pane[i] setNeedsDisplayInRect:CGRectOffset(r, -pane[i]->at.x, -pane[i]->at.y)];
}
@end

#undef HG_PANES
