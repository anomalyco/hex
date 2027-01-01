#import "screen_picker_view.h"
#import "screen_picker_geom.h"
#import "screen_picker_reticle.h"

static NSRect appkit_rect(CGRect r) { double h = hex_sp_main_height(); return NSMakeRect(r.origin.x, h - (r.origin.y + r.size.height), r.size.width, r.size.height); }
static NSPoint clamp_pt(NSPoint p, NSRect b) { return NSMakePoint(MAX(0.0, MIN(p.x, b.size.width)), MAX(0.0, MIN(p.y, b.size.height))); }
static BOOL picker_space_unmodified(NSEvent *e) { return !e.isARepeat && (e.modifierFlags & (NSEventModifierFlagShift | NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagCommand | NSEventModifierFlagFunction)) == 0; }

@implementation HexPickerPanel
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return NO; }
- (void)keyDown:(NSEvent *)e {
    if (e.keyCode == 53) { if (!e.isARepeat && self.onEscape) self.onEscape(); return; }
    if (e.keyCode == 49) { if (picker_space_unmodified(e) && self.onSpace) self.onSpace(); return; }
    [super keyDown:e];
}
- (void)flagsChanged:(NSEvent *)e { if (self.onFlags) self.onFlags(e.modifierFlags); [super flagsChanged:e]; }
- (void)cancelOperation:(nullable id)sender { (void)sender; if (self.onEscape) self.onEscape(); }
- (void)orderOut:(nullable id)sender {
    BOOL wasVis = self.isVisible;
    [super orderOut:sender];
    if (wasVis && self.onDismiss) self.onDismiss();
}
@end

@implementation HexPickerView
- (instancetype)initWithFrame:(NSRect)f screen:(NSScreen *)s controller:(HexPickerController *)c {
    if (!(self = [super initWithFrame:f])) return nil;
    screen = s; ctrl = c; self.wantsLayer = YES;
    self.layer.backgroundColor = NSColor.clearColor.CGColor; self.layer.opaque = NO;
    return self;
}
- (void)dealloc { hex_rt_release_frozen(&frozenImage, &frozenLayer, YES); }
- (BOOL)isOpaque { return NO; }
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)acceptsFirstMouse:(nullable NSEvent *)e { (void)e; return YES; }
- (BOOL)isFlipped { return NO; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (trackingArea) [self removeTrackingArea:trackingArea];
    NSTrackingAreaOptions opts = NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved |
        NSTrackingCursorUpdate | NSTrackingActiveAlways | NSTrackingInVisibleRect;
    trackingArea = [[NSTrackingArea alloc] initWithRect:self.bounds options:opts owner:self userInfo:nil];
    [self addTrackingArea:trackingArea];
}
- (void)resetCursorRects {
    BOOL hasBar = (ctrl && ctrl->toolbarHost == self && ctrl->toolbar && !ctrl->toolbar.hidden);
    hex_rt_add_cursor_rects(self, hasBar ? NSRectToCGRect(ctrl->toolbar.frame) : CGRectZero, hasBar);
}
- (void)cursorUpdate:(NSEvent *)e {
    (void)e;
    [(overToolbar ? [NSCursor arrowCursor] : hex_rt_blank_cursor()) set];
}
- (NSRect)localRectForCG:(CGRect)cg { return [self convertRect:[self.window convertRectFromScreen:appkit_rect(cg)] fromView:nil]; }
- (void)drawRect:(NSRect)dirtyRect {
    CGContextRef ctx = [[NSGraphicsContext currentContext] CGContext];
    if (!ctx) return;
    uint64_t m = ctrl ? ctrl->mode : 0;
    BOOL frzOn = frozenImage != NULL && hex_picker_frozen_active(m, hex_sp_shot_timer()) != 0;
    CGRect b = NSRectToCGRect(self.bounds), cut = CGRectNull, stroke = CGRectNull, anchor = CGRectNull;
    if (frozenLayer) CGContextClearRect(ctx, NSRectToCGRect(dirtyRect));
    else hex_rt_draw_bg(ctx, b, frozenImage, frzOn);
    BOOL hasCut = NO; NSString *badge = nil;
    if ((m == 0 || m == 3 || m == 4) && hasSelection) {
        badge = hex_rt_area_selection(NSRectToCGRect(selectionRect), b, dragging, &cut);
        if (badge) { stroke = anchor = cut; hasCut = YES; }
    } else if (m == 1 && ctrl && ctrl->hasHover && !CGRectIsNull(ctrl->hoverRectCG)) {
        CGRect local = NSRectToCGRect([self localRectForCG:ctrl->hoverRectCG]);
        CGRect vis = CGRectIntersection(local, b);
        if (!CGRectIsNull(vis) && vis.size.width > 0.5 && vis.size.height > 0.5) { cut = vis; hasCut = YES; stroke = local; anchor = vis; badge = ctrl->hoverTitle; }
    } else if (m == 2 && ctrl && ctrl->hasHover && hex_sp_display_id(screen) == ctrl->hoverTarget) {
        cut = stroke = CGRectInset(b, 2.0, 2.0); hasCut = YES; anchor = b; badge = ctrl->hoverTitle;
    }
    CGFloat scale = (self.window && self.window.backingScaleFactor > 0.0) ? self.window.backingScaleFactor : (screen ? screen.backingScaleFactor : 2.0);
    hex_rt_draw_overlay_opts(ctx, m, b, 0.34, frozenLayer != nil, hasCut, cut, stroke, anchor, badge, (m == 0 || m == 3 || m == 4) && hasCut,
                             dragging, hasCursor, overToolbar, cursorPt, dragStart, scale, frzOn ? frozenImage : NULL, ctrl && ctrl->showLoupe && frzOn, hex_sp_cursor_info());
}
- (void)mouseEntered:(NSEvent *)e { (void)e; [ctrl mouseMovedAtAppKitPoint:[NSEvent mouseLocation]]; }
- (void)mouseExited:(NSEvent *)e { (void)e; if (hasCursor || overToolbar) { hasCursor = NO; overToolbar = NO; [self setNeedsDisplay:YES]; } [ctrl mouseMovedAtAppKitPoint:[NSEvent mouseLocation]]; }
- (void)mouseMoved:(NSEvent *)e { [ctrl updateLoupeFromFlags:e.modifierFlags]; [ctrl mouseMovedAtAppKitPoint:[NSEvent mouseLocation]]; }
- (void)mouseDown:(NSEvent *)e {
    if (!ctrl) return;
    [ctrl updateLoupeFromFlags:e.modifierFlags];
    [self.window makeFirstResponder:self];
    uint64_t m = ctrl->mode;
    if (m == 1 || m == 2) {
        [ctrl mouseMovedAtAppKitPoint:[NSEvent mouseLocation]];
        if (ctrl->hasHover) [ctrl confirmWithMode:m target:ctrl->hoverTarget rectCG:ctrl->hoverRectCG]; return;
    }
    NSPoint p = clamp_pt([self convertPoint:e.locationInWindow fromView:nil], self.bounds);
    dragging = YES; dragStart = p; cursorPt = p; hasCursor = YES; overToolbar = NO;
    hasSelection = NO; selectionRect = NSMakeRect(p.x, p.y, 0.0, 0.0);
    [hex_rt_blank_cursor() set]; [self setNeedsDisplay:YES];
}
- (void)mouseDragged:(NSEvent *)e {
    if (!dragging) return;
    [ctrl updateLoupeFromFlags:e.modifierFlags];
    NSPoint oldPt = cursorPt;
    NSPoint cur = clamp_pt([self convertPoint:e.locationInWindow fromView:nil], self.bounds);
    cursorPt = cur; hasCursor = YES; overToolbar = NO;
    BOOL isRec = (ctrl && ctrl->mode == 3);
    BOOL withLoupe = (ctrl && ctrl->showLoupe && ctrl->mode == 0 && frozenImage != NULL && hex_picker_frozen_active(0u, hex_sp_shot_timer()));
    hex_rt_apply_drag(self, dragStart, oldPt, cur, isRec, withLoupe, &selectionRect, &hasSelection);
}
- (void)mouseUp:(NSEvent *)e {
    if (!dragging) return;
    dragging = NO;
    if (!ctrl) return;
    NSPoint cur = clamp_pt([self convertPoint:e.locationInWindow fromView:nil], self.bounds);
    cursorPt = cur; hasCursor = YES;
    overToolbar = (ctrl->toolbarHost == self && ctrl->toolbar && !ctrl->toolbar.hidden && NSPointInRect(cur, ctrl->toolbar.frame));
    double rx = 0.0, ry = 0.0, rw = 0.0, rh = 0.0;
    uint64_t m = ctrl->mode;
    if (hex_picker_finalize_rect(dragStart.x, dragStart.y, cur.x, cur.y, self.bounds.size.width, self.bounds.size.height, (m == 3) ? 1 : 0, &rx, &ry, &rw, &rh)) {
        selectionRect = NSMakeRect(rx, ry, rw, rh);
        NSRect scr = [self.window convertRectToScreen:[self convertRect:selectionRect toView:nil]];
        [ctrl confirmWithMode:m target:hex_sp_display_id(self->screen) rectCG:hex_sp_cg_rect(scr)];
    } else {
        // Zero-area click never commits fullscreen Record; use Space or an explicit drag (Hex #4152/#4268).
        hasSelection = NO;
        [(overToolbar ? [NSCursor arrowCursor] : hex_rt_blank_cursor()) set];
        [self setNeedsDisplay:YES];
    }
}
// Control+left-click starts a pixel-aimed drag while the loupe is held open instead of opening a menu.
- (void)rightMouseDown:(NSEvent *)e { if (e.buttonNumber == 0) [self mouseDown:e]; else [super rightMouseDown:e]; }
- (void)rightMouseDragged:(NSEvent *)e { if (e.buttonNumber == 0) [self mouseDragged:e]; else [super rightMouseDragged:e]; }
- (void)rightMouseUp:(NSEvent *)e { if (e.buttonNumber == 0) [self mouseUp:e]; else [super rightMouseUp:e]; }
- (void)flagsChanged:(NSEvent *)e { [ctrl updateLoupeFromFlags:e.modifierFlags]; [super flagsChanged:e]; }
- (void)keyDown:(NSEvent *)e {
    if (e.keyCode == 53) { if (!e.isARepeat) [ctrl cancel]; }
    else if (e.keyCode == 49) { if (picker_space_unmodified(e)) [ctrl handleSpace]; }
    else [super keyDown:e];
}
- (void)cancelOperation:(nullable id)sender { (void)sender; [ctrl cancel]; }
@end

#ifdef HEX_PARITY_SNAPSHOT
@interface HexSnapPickerReticleView : NSView { @public uint64_t mode; BOOL dragging, dark; CGRect sel; NSPoint cursor; }
@end
@implementation HexSnapPickerReticleView
- (BOOL)isFlipped { return NO; }
- (void)drawRect:(NSRect)dirtyRect { (void)dirtyRect; hex_rt_draw_snapshot(self, mode, dragging, sel, cursor, dark); }
@end
NSView *hex_snap_picker_reticle(uint64_t mode, BOOL dragging, CGRect sel, NSPoint cursor, BOOL dark) {
    HexSnapPickerReticleView *v = [[HexSnapPickerReticleView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 220.0, 160.0)];
    v->mode = mode; v->dragging = dragging; v->sel = sel; v->cursor = cursor; v->dark = dark;
    return v;
}
#endif
