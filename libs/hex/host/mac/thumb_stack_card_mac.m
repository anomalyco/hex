#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreImage/CoreImage.h>
#import <CoreMedia/CoreMedia.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import "hex_glass_kit.h"
#import "thumb_stack_geom.h"
#import "thumb_stack_views.h"
#import "thumb_stack_card.h"
#import <dispatch/dispatch.h>
#include <math.h>
#include <sys/stat.h>

// Quick Access thumbnail card view, hit-target button, and async media/blur helpers.
// Mirrors Rust Hex's card and targets (screenshot_thumbnail.rs, controls.rs, card/*.rs).
static BOOL gSwallowSwipeMomentum = NO;

static inline CIContext *sharedCIContext(void) {
    static CIContext *ctx; static dispatch_once_t once;
    dispatch_once(&once, ^{ ctx = [CIContext contextWithOptions:@{kCIContextCacheIntermediates: @NO}]; });
    return ctx;
}
static inline dispatch_queue_t thumbLoadQueue(void) {
    static dispatch_queue_t q; static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t a = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0);
        q = dispatch_queue_create("com.bloodhex.thumb.load", a);
    });
    return q;
}
void hex_ts_render_blurred_variants(CGImageRef src, CGImageRef *outCover, CGImageRef *outHover) {
    *outCover = NULL; *outHover = NULL;
    if (!src) return;
    CGFloat sw = (CGFloat)CGImageGetWidth(src), sh = (CGFloat)CGImageGetHeight(src);
    if (sw <= 0.0 || sh <= 0.0) return;
    CIContext *ctx = sharedCIContext();
    CIImage *ci = [CIImage imageWithCGImage:src];
    if (!ci) return;
    CGRect fit = aspectFitRect(sw, sh, kCardW, kCardH);
    if (fit.size.width < kCardW - 0.5 || fit.size.height < kCardH - 0.5) {
        CGFloat fillScale = MAX((kCardW * kCoverScale) / sw, (kCardH * kCoverScale) / sh);
        CGAffineTransform xf = CGAffineTransformConcat(
            CGAffineTransformMakeScale(fillScale, fillScale),
            CGAffineTransformMakeTranslation((kCardW - sw * fillScale) * 0.5, (kCardH - sh * fillScale) * 0.5));
        CIImage *cov = [[[ci imageByApplyingTransform:xf] imageByClampingToExtent]
            imageByApplyingGaussianBlurWithSigma:kCoverBlur];
        *outCover = [ctx createCGImage:cov fromRect:CGRectMake(0, 0, kCardW, kCardH)];
    }
    CGFloat sc = 2.0;
    CGFloat bw = MAX(1.0, ceil(fit.size.width * sc)), bh = MAX(1.0, ceil(fit.size.height * sc));
    CIImage *hov = [[[ci imageByApplyingTransform:CGAffineTransformMakeScale(bw / sw, bh / sh)]
        imageByClampingToExtent] imageByApplyingGaussianBlurWithSigma:kActionBlur * sc];
    *outHover = [ctx createCGImage:hov fromRect:CGRectMake(0, 0, bw, bh)];
}

@implementation ThumbHitButton
- (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)needsPanelToBecomeKey { return NO; }
- (BOOL)becomeFirstResponder {
    BOOL ok = [super becomeFirstResponder];
    if (ok && self.onFocusChange) self.onFocusChange(YES);
    return ok;
}
- (BOOL)resignFirstResponder {
    BOOL ok = [super resignFirstResponder];
    if (ok && self.onFocusChange) self.onFocusChange(NO);
    return ok;
}
- (void)drawRect:(NSRect)dirty { (void)dirty; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (self.area) [self removeTrackingArea:self.area];
    NSTrackingAreaOptions o = NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect;
    self.area = [[NSTrackingArea alloc] initWithRect:self.bounds options:o owner:self userInfo:nil];
    [self addTrackingArea:self.area];
}
- (void)mouseEntered:(NSEvent *)e { (void)e; self.pointerInside = YES; if (self.onStateChange) self.onStateChange(); }
- (void)mouseExited:(NSEvent *)e { (void)e; self.pointerInside = NO; if (self.onStateChange) self.onStateChange(); }
- (void)highlight:(BOOL)flag { [super highlight:flag]; if (self.onStateChange) self.onStateChange(); }
// Bypass NSButton's modal tracking loop so drags past 4 pt start the card's file drag cleanly.
- (void)mouseDown:(NSEvent *)e {
    if (!self.enabled || self.hidden) return;
    self.downPoint = [self convertPoint:e.locationInWindow fromView:nil];
    self.trackingPress = YES;
    self.forwardedDrag = NO;
    [self highlight:YES];
}
- (void)mouseDragged:(NSEvent *)e {
    if (!self.trackingPress || self.forwardedDrag) return;
    NSPoint p = [self convertPoint:e.locationInWindow fromView:nil];
    CGFloat dx = p.x - self.downPoint.x;
    CGFloat dy = p.y - self.downPoint.y;
    if (thumbDragPastThreshold(dx, dy)) {
        self.forwardedDrag = YES;
        self.trackingPress = NO;
        [self highlight:NO];
        if (self.onBeginDrag) self.onBeginDrag(e);
        return;
    }
    [self highlight:NSPointInRect(p, self.bounds)];
}
- (void)mouseUp:(NSEvent *)e {
    BOOL shouldFire = self.trackingPress && !self.forwardedDrag;
    self.trackingPress = NO;
    self.forwardedDrag = NO;
    [self highlight:NO];
    if (!shouldFire || !self.enabled || !self.target || !self.action) return;
    NSPoint p = [self convertPoint:e.locationInWindow fromView:nil];
    if (NSPointInRect(p, self.bounds)) {
        [self sendAction:self.action to:self.target];
    }
}
- (void)scrollWheel:(NSEvent *)e {
    if (self.superview) [self.superview scrollWheel:e];
    else [super scrollWheel:e];
}
@end

@implementation ThumbCardView { CGImageRef _srcImage, _coverImage, _hoverImage; ThumbSwipeState _swipe; }
- (BOOL)isFlipped { return YES; }
- (instancetype)initWithPath:(NSString *)path kind:(uint64_t)kind snapshot:(BOOL)snapshot {
    if ((self = [super initWithFrame:NSMakeRect(0, 0, kCardW, kCardH)])) {
        _filePath = [path copy] ?: @"";
        _kind = kind & 0xffu;
        _tempLease = (kind & kThumbKindFlagTempLease) != 0;
        _snapshotMode = snapshot;
        self.wantsLayer = YES;
        self.layerContentsRedrawPolicy = NSViewLayerContentsRedrawOnSetNeedsDisplay;
        self.layer.cornerRadius = kCardR;
        self.layer.cornerCurve = kCACornerCurveContinuous;
        self.layer.masksToBounds = YES;
        [self refreshChrome];
        if (!snapshot) { [self buildHitButtons]; [self syncButtons]; [self loadMediaAsync]; [self updateIdleTimer]; }
    }
    return self;
}
- (void)dealloc {
    [[NSNotificationCenter defaultCenter] removeObserver:self];
    [_idleTimer invalidate]; [_copiedTimer invalidate];
    if (_srcImage) CGImageRelease(_srcImage);
    if (_coverImage) CGImageRelease(_coverImage);
    if (_hoverImage) CGImageRelease(_hoverImage);
}
- (BOOL)isDark {
    if (self.snapshotMode) return self.forceDark;
    NSString *m = [self.effectiveAppearance bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]];
    return [m isEqualToString:NSAppearanceNameDarkAqua];
}
- (void)refreshChrome {
    BOOL dark = [self isDark];
    self.layer.borderWidth = 0.0;
    self.layer.backgroundColor = (dark ? [NSColor colorWithSRGBRed:0.10 green:0.10 blue:0.11 alpha:1.0]
                                       : [NSColor colorWithSRGBRed:0.95 green:0.95 blue:0.96 alpha:1.0]).CGColor;
}
- (void)viewDidChangeEffectiveAppearance { [super viewDidChangeEffectiveAppearance]; [self refreshChrome]; [self setNeedsDisplay:YES]; }
- (void)setSourceCGImage:(CGImageRef)img cover:(CGImageRef)cover hover:(CGImageRef)hover {
    if (_srcImage != img) { if (_srcImage) CGImageRelease(_srcImage); _srcImage = img ? CGImageRetain(img) : NULL; }
    if (_coverImage != cover) { if (_coverImage) CGImageRelease(_coverImage); _coverImage = cover ? CGImageRetain(cover) : NULL; }
    if (_hoverImage != hover) { if (_hoverImage) CGImageRelease(_hoverImage); _hoverImage = hover ? CGImageRetain(hover) : NULL; }
    [self setNeedsDisplay:YES];
}
- (ThumbHitButton *)makeHitButton:(NSRect)frame label:(NSString *)label action:(SEL)sel {
    ThumbHitButton *b = [[ThumbHitButton alloc] initWithFrame:frame];
    b.bordered = NO; b.transparent = YES; b.title = @""; b.toolTip = label;
    [b setAccessibilityLabel:label]; b.target = self; b.action = sel;
    __weak ThumbCardView *ws = self;
    b.onStateChange = ^{ [ws setNeedsDisplay:YES]; };
    b.onBeginDrag = ^(NSEvent *ev) { [ws beginFileDragWithEvent:ev]; };
    b.onFocusChange = ^(BOOL focused) { ThumbCardView *s = ws; if (s) s.focused = focused && (!s.window || s.window.isKeyWindow); };
    [self addSubview:b];
    return b;
}
- (void)buildHitButtons {
    BOOL rec = (self.kind == 1);
    ThumbCardLayout lay = thumbCardLayout(kCardW, kCardH);
    self.btnDismiss = [self makeHitButton:lay.dismissHit label:@"Dismiss" action:@selector(dismissClicked:)];
    self.btnDismiss.toolTip = self.tempLease ? @"Dismiss · Not saved" : thumbDismissTooltip(self.filePath, NSTemporaryDirectory());
    self.btnTopRight = [self makeHitButton:lay.topRightHit
                                     label:(rec ? @"Play" : @"Pin to screen")
                                    action:(rec ? @selector(playClicked:) : @selector(pinClicked:))];
    self.btnCopy = [self makeHitButton:lay.copyHit label:@"Copy" action:@selector(copyClicked:)];
    self.btnEdit = [self makeHitButton:lay.editHit
                                 label:(rec ? @"Open video editor" : @"Annotate") action:@selector(openClicked:)];
    self.btnTrash = [self makeHitButton:lay.trashHit label:hex_ts_delete_label() action:@selector(trashClicked:)];
    self.btnTrailing = [self makeHitButton:lay.trailingHit
                                     label:(rec ? @"Reveal in Finder" : @"More")
                                    action:(rec ? @selector(revealClicked:) : @selector(moreClicked:))];
}
- (BOOL)isActive {
    return (self.hovered || self.menuOpen) && !self.dragStarted && !self.swipeActive && fabs(self.swipeOffset) <= kSwipeHideActionsEps;
}
- (void)syncButtons {
    if (self.snapshotMode) return;
    BOOL show = [self isActive];
    // Keep hover buttons mounted (inert and hidden from accessibility) while a file drag is live.
    BOOL keep = show || self.dragStarted;
    NSArray<ThumbHitButton *> *all = @[self.btnDismiss, self.btnTopRight, self.btnCopy, self.btnEdit, self.btnTrash, self.btnTrailing];
    for (ThumbHitButton *b in all) {
        b.hidden = !keep;
        b.enabled = show;
        [b setAccessibilityElement:show];
    }
    self.btnDismiss.enabled = show && !self.deletePending;
    self.btnTrash.enabled = show && !self.deletePending;
    NSString *lbl = self.copied ? @"Copied" : @"Copy";
    self.btnCopy.toolTip = lbl; [self.btnCopy setAccessibilityLabel:lbl];
    NSString *dlbl = hex_ts_delete_label();
    self.btnTrash.toolTip = dlbl; [self.btnTrash setAccessibilityLabel:dlbl];
}
- (void)setEditorOpen:(BOOL)v { if (_editorOpen == v) return; _editorOpen = v; [self updateIdleTimer]; }
- (void)setFocused:(BOOL)v { if (_focused == v) return; _focused = v; [self updateIdleTimer]; }
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)needsPanelToBecomeKey { return NO; }
- (BOOL)hasFocus {
    if (_focused && self.window && !self.window.isKeyWindow) _focused = NO;
    if (!_focused) return NO;
    return self.window == nil || self.window.isKeyWindow;
}
- (BOOL)becomeFirstResponder { BOOL ok = [super becomeFirstResponder]; if (ok) self.focused = self.window ? self.window.isKeyWindow : YES; return ok; }
- (BOOL)resignFirstResponder { BOOL ok = [super resignFirstResponder]; if (ok) self.focused = NO; return ok; }
- (BOOL)isFocusOwner {
    NSWindow *w = self.window; NSResponder *r = w.firstResponder;
    if (!w || !w.isKeyWindow || !r) return NO;
    return r == self || ([r isKindOfClass:[NSView class]] && [(NSView *)r isDescendantOf:self]);
}
- (void)syncFocus { self.focused = [self isFocusOwner]; }
- (void)windowFocusChanged:(NSNotification *)n { (void)n; [self syncFocus]; }
- (void)viewDidMoveToWindow {
    [super viewDidMoveToWindow];
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter]; [nc removeObserver:self];
    NSWindow *w = self.window;
    if (w && !self.snapshotMode) {
        for (NSNotificationName name in @[NSWindowDidBecomeKeyNotification, NSWindowDidResignKeyNotification])
            [nc addObserver:self selector:@selector(windowFocusChanged:) name:name object:w];
    }
    if (!self.snapshotMode) [self syncFocus];
}
- (void)updateIdleTimer {
    if (self.snapshotMode) return;
    BOOL on = hex_ts_auto_close_enabled();
    // Skip auto-close for non-restorable temporary-lease cards (Hex #4319), editor-open cards, and keyboard focus.
    if (!on || self.tempLease || self.editorOpen || [self hasFocus] || self.hovered || self.menuOpen || self.dragStarted || self.copied || self.deletePending || self.swipeActive || fabs(self.swipeOffset) > 0.0) {
        [self.idleTimer invalidate]; self.idleTimer = nil; return;
    }
    if (self.idleTimer) return;
    __weak ThumbCardView *ws = self;
    self.idleTimer = [NSTimer timerWithTimeInterval:kAutoCloseSec repeats:NO block:^(NSTimer *t) {
        (void)t; ThumbCardView *s = ws; if (!s) return;
        s.idleTimer = nil;
        if (!hex_ts_auto_close_enabled()) return;
        if (!s.tempLease && !s.editorOpen && ![s hasFocus] && !s.hovered && !s.menuOpen && !s.dragStarted && !s.copied && !s.deletePending && !s.swipeActive && fabs(s.swipeOffset) == 0.0 && s.onDismiss) s.onDismiss(s);
    }];
    [[NSRunLoop mainRunLoop] addTimer:self.idleTimer forMode:NSRunLoopCommonModes];
}
- (void)flashCopied {
    self.copied = YES; hg_fade(self, 0.12); [self syncButtons]; [self setNeedsDisplay:YES]; [self updateIdleTimer];
    [self.copiedTimer invalidate];
    __weak ThumbCardView *ws = self;
    self.copiedTimer = [NSTimer timerWithTimeInterval:kCopiedNoteSec repeats:NO block:^(NSTimer *t) {
        (void)t; ThumbCardView *s = ws; if (!s) return;
        s.copiedTimer = nil; s.copied = NO; hg_fade(s, 0.2); [s syncButtons]; [s setNeedsDisplay:YES]; [s updateIdleTimer];
    }];
    [[NSRunLoop mainRunLoop] addTimer:self.copiedTimer forMode:NSRunLoopCommonModes];
}
- (void)stop {
    [self.idleTimer invalidate]; self.idleTimer = nil;
    [self.copiedTimer invalidate]; self.copiedTimer = nil;
    thumbSwipeClearTrack(&_swipe); self.swipeActive = NO; self.swipeOffset = 0.0;
    self.imageGeneration++; self.onAction = nil; self.onDismiss = nil; self.onManualDismiss = nil;
}
- (void)setHovered:(BOOL)hovered {
    if (_hovered == hovered) return;
    _hovered = hovered; if (!hg_reduce_motion()) hg_fade(self, 0.14); [self syncButtons]; [self setNeedsDisplay:YES]; [self updateIdleTimer];
}
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (self.snapshotMode) return;
    if (self.trackingArea) [self removeTrackingArea:self.trackingArea];
    NSTrackingAreaOptions o = NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect;
    self.trackingArea = [[NSTrackingArea alloc] initWithRect:self.bounds options:o owner:self userInfo:nil];
    [self addTrackingArea:self.trackingArea];
}
- (void)mouseEntered:(NSEvent *)e { (void)e; self.hovered = YES; }
- (void)mouseExited:(NSEvent *)e { (void)e; self.hovered = NO; }
- (void)syncHoverFromPointer {
    if (self.snapshotMode || !self.window) return;
    NSPoint p = [self convertPoint:self.window.mouseLocationOutsideOfEventStream fromView:nil];
    self.hovered = NSPointInRect(p, self.bounds);
}
- (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }
- (void)beginFileDragWithEvent:(NSEvent *)e {
    if (self.dragStarted || self.deletePending || self.filePath.length == 0) return;
    [self cancelSwipeAnimated:NO];
    self.dragStarted = YES; [self syncButtons]; [self setNeedsDisplay:YES]; [self updateIdleTimer];
    NSDraggingItem *item = [[NSDraggingItem alloc] initWithPasteboardWriter:[NSURL fileURLWithPath:self.filePath]];
    NSImage *dragImg = _srcImage ? [[NSImage alloc] initWithCGImage:_srcImage size:self.bounds.size]
                                 : [[NSImage alloc] initWithSize:self.bounds.size];
    [item setDraggingFrame:self.bounds contents:dragImg];
    [self beginDraggingSessionWithItems:@[item] event:e source:self];
}
- (void)mouseDown:(NSEvent *)e { self.mouseDownPoint = [self convertPoint:e.locationInWindow fromView:nil]; self.dragStarted = NO; }
- (void)mouseDragged:(NSEvent *)e {
    if (self.dragStarted || self.deletePending || self.filePath.length == 0) return;
    NSPoint p = [self convertPoint:e.locationInWindow fromView:nil];
    if (!thumbDragPastThreshold(p.x - self.mouseDownPoint.x, p.y - self.mouseDownPoint.y)) return;
    [self beginFileDragWithEvent:e];
}
- (void)cancelSwipeAnimated:(BOOL)animated {
    BOOL hadOffset = self.swipeActive || fabs(self.swipeOffset) > 0.0;
    thumbSwipeClearTrack(&_swipe);
    self.swipeActive = NO; self.swipeOffset = 0.0;
    if (!hadOffset) return;
    NSPanel *p = self.panel;
    if (p && !NSIsEmptyRect(self.restFrame)) {
        if (animated && !hg_reduce_motion()) {
            [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
                ctx.duration = 0.28; ctx.timingFunction = hg_springy();
                [p.animator setFrame:self.restFrame display:YES]; [p.animator setAlphaValue:1.0];
            } completionHandler:nil];
        } else {
            [p setFrame:self.restFrame display:YES]; p.alphaValue = 1.0;
        }
    }
    [self syncButtons]; [self setNeedsDisplay:YES]; [self updateIdleTimer];
}
- (void)scrollWheel:(NSEvent *)e {
    if (self.snapshotMode) return;
    if (e.momentumPhase != NSEventPhaseNone) {
        ThumbSwipePhase mp = thumbMapEventPhase(e.momentumPhase);
        if (gSwallowSwipeMomentum) {
            if (mp == ThumbSwipePhaseEnded || mp == ThumbSwipePhaseCancelled) gSwallowSwipeMomentum = NO;
            return;
        }
        if (thumbSwipeFeed(&_swipe, 0.0, 0.0, thumbSwipeSign(self.corner), e.timestamp, mp, YES, kCardW) == ThumbSwipeSwallowed) return;
        [super scrollWheel:e];
        return;
    }
    gSwallowSwipeMomentum = NO;
    if (e.phase == NSEventPhaseMayBegin) return;
    ThumbSwipePhase phase = thumbMapEventPhase(e.phase);
    NSEventModifierFlags mods = e.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift);
    if (!e.hasPreciseScrollingDeltas || mods != 0) {
        if (self.swipeActive && (phase == ThumbSwipePhaseEnded || phase == ThumbSwipePhaseCancelled)) { [self cancelSwipeAnimated:YES]; return; }
        if (phase != ThumbSwipePhaseChanged) thumbSwipeClearTrack(&_swipe);
        [super scrollWheel:e];
        return;
    }
    if (self.deletePending) {
        if (self.swipeActive || fabs(self.swipeOffset) > 0.0) [self cancelSwipeAnimated:YES];
        return;
    }
    if (self.dragStarted || self.menuOpen) return;
    CGFloat dx = e.scrollingDeltaX, dy = e.scrollingDeltaY;
    if (!e.isDirectionInvertedFromDevice) { dx = -dx; dy = -dy; }
    CGFloat sign = thumbSwipeSign(self.corner);
    ThumbSwipeResult res = thumbSwipeFeed(&_swipe, dx, dy, sign, e.timestamp, phase, NO, kCardW);
    if (res == ThumbSwipeMoved) {
        self.swipeActive = YES; self.swipeOffset = _swipe.offset;
        NSPanel *p = self.panel;
        if (p && !NSIsEmptyRect(self.restFrame)) {
            NSRect f = self.restFrame; f.origin.x += self.swipeOffset;
            [p setFrame:f display:YES]; p.alphaValue = thumbSwipeOpacity(self.swipeOffset, sign, kCardW);
        }
        [self syncButtons]; [self setNeedsDisplay:YES]; [self updateIdleTimer];
    } else if (res == ThumbSwipeDismiss) {
        gSwallowSwipeMomentum = _swipe.swallowMomentum;
        self.swipeActive = NO; self.swipeOffset = 0.0;
        [self triggerManualDismiss];
    } else if (res == ThumbSwipeSnapBack) {
        gSwallowSwipeMomentum = _swipe.swallowMomentum;
        [self cancelSwipeAnimated:YES];
    } else if (res == ThumbSwipeIgnored) {
        [super scrollWheel:e];
    }
}
- (void)mouseUp:(NSEvent *)e {
    (void)e; BOOL wasDrag = self.dragStarted; self.dragStarted = NO;
    if (!wasDrag && self.filePath.length > 0) [self emit:1];
}
- (NSDragOperation)draggingSession:(NSDraggingSession *)s sourceOperationMaskForDraggingContext:(NSDraggingContext)c {
    (void)s; (void)c; return NSDragOperationCopy | NSDragOperationMove | NSDragOperationGeneric;
}
- (void)draggingSession:(NSDraggingSession *)s endedAtPoint:(NSPoint)p operation:(NSDragOperation)o {
    (void)s; (void)p; (void)o; self.dragStarted = NO; [self syncHoverFromPointer]; [self syncButtons]; [self setNeedsDisplay:YES]; [self updateIdleTimer];
}
- (NSMenu *)buildMenuFull:(BOOL)full {
    BOOL rec = (self.kind == 1);
    NSMenu *m = [[NSMenu alloc] initWithTitle:@""]; m.delegate = self; m.autoenablesItems = NO;
    if (!full) {
        addMenuItem(m, @"Copy Image", @selector(copyClicked:), self);
        addMenuItem(m, @"Open in Editor", @selector(openClicked:), self);
        addMenuItem(m, @"Pin to Screen", @selector(pinClicked:), self);
        addMenuItem(m, @"Reveal in Finder", @selector(revealClicked:), self);
    } else {
        addMenuItem(m, rec ? @"Open Video Editor" : @"Open in Editor", @selector(openClicked:), self);
        if (rec) addMenuItem(m, @"Play", @selector(playClicked:), self);
        else addMenuItem(m, @"Pin to Screen", @selector(pinClicked:), self);
        addMenuItem(m, rec ? @"Copy" : @"Copy Image", @selector(copyClicked:), self);
        addMenuItem(m, @"Reveal in Finder", @selector(revealClicked:), self);
    }
    [m addItem:[NSMenuItem separatorItem]];
    if (full) {
        NSMenuItem *di = [m addItemWithTitle:@"Dismiss" action:@selector(dismissClicked:) keyEquivalent:@""];
        di.target = self; di.enabled = !self.deletePending;
    }
    NSMenuItem *ti = [m addItemWithTitle:hex_ts_delete_label() action:@selector(trashClicked:) keyEquivalent:@""];
    ti.target = self; ti.enabled = !self.deletePending;
    return m;
}
- (NSMenu *)menuForEvent:(NSEvent *)e { (void)e; return [self buildMenuFull:YES]; }
- (void)menuWillOpen:(NSMenu *)m { (void)m; self.menuOpen = YES; [self syncButtons]; [self setNeedsDisplay:YES]; [self updateIdleTimer]; }
- (void)menuDidClose:(NSMenu *)m { (void)m; self.menuOpen = NO; [self syncHoverFromPointer]; [self syncButtons]; [self setNeedsDisplay:YES]; [self updateIdleTimer]; }
- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    CGContextRef cg = [[NSGraphicsContext currentContext] CGContext];
    if (!cg) return;
    CGRect b = CGRectMake(0, 0, kCardW, kCardH);
    BOOL dark = [self isDark], active = [self isActive];
    CGContextSaveGState(cg);
    hg_clip(cg, b, kCardR);
    NSColor *bg = dark ? [NSColor colorWithSRGBRed:0.10 green:0.10 blue:0.11 alpha:1.0]
                       : [NSColor colorWithSRGBRed:0.95 green:0.95 blue:0.96 alpha:1.0];
    CGContextSetFillColorWithColor(cg, bg.CGColor); CGContextFillRect(cg, b);
    if (_srcImage) {
        CGRect fit = aspectFitRect((CGFloat)CGImageGetWidth(_srcImage), (CGFloat)CGImageGetHeight(_srcImage), kCardW, kCardH);
        if (_coverImage) {
            drawCGImageFlipped(cg, _coverImage, b);
            CGContextSetFillColorWithColor(cg, [NSColor colorWithWhite:0.0 alpha:0.26].CGColor);
            CGContextFillRect(cg, b);
        }
        drawCGImageFlipped(cg, _srcImage, fit);
        if (active && _hoverImage) {
            CGContextSaveGState(cg); CGContextClipToRect(cg, fit); drawCGImageFlipped(cg, _hoverImage, fit); CGContextRestoreGState(cg);
        }
    }
    if (active) { CGContextSetFillColorWithColor(cg, [NSColor colorWithWhite:0.0 alpha:0.35].CGColor); CGContextFillRect(cg, b); }
    hg_stroke(cg, b, kCardR, 0.5, dark || active || _srcImage ? hg_white(0.24) : hg_black(0.12));
    if (!active) thumbDrawBadge(cg, self.kind, self.hasDuration, self.durationSec, self.fileBytes, self.hasAudio, self.snapshotMode);
    if (active) {
        BOOL rec = (self.kind == 1);
        ThumbCardLayout lay = thumbCardLayout(kCardW, kCardH);
        CGFloat lC = kCorner + kTarget * 0.5, rC = kCardW - lC, tC = lC, bC = kCardH - lC;
        thumbDrawCircle(cg, CGPointMake(lC, tC), kCornerFace, ThumbGlyphClose, self.btnDismiss);
        thumbDrawCircle(cg, CGPointMake(rC, tC), kCornerFace, rec ? ThumbGlyphPlay : ThumbGlyphPin, self.btnTopRight);
        thumbDrawCopyPill(cg, lay.copyFace, self.btnCopy, self.copied);
        thumbDrawEditCircle(cg, lay.editCenter, rec ? ThumbGlyphScissors : ThumbGlyphPencil, self.btnEdit);
        thumbDrawCircle(cg, CGPointMake(lC, bC), kCornerFace, ThumbGlyphTrash, self.btnTrash);
        thumbDrawCircle(cg, CGPointMake(rC, bC), kCornerFace, rec ? ThumbGlyphFolder : ThumbGlyphDots, self.btnTrailing);
    }
    CGContextRestoreGState(cg);
}
- (void)publishImage:(CGImageRef)img bytes:(uint64_t)fbytes gen:(uint64_t)gen {
    CGImageRef cov = NULL, hov = NULL; hex_ts_render_blurred_variants(img, &cov, &hov);
    __weak ThumbCardView *ws = self;
    dispatch_async(dispatch_get_main_queue(), ^{
        ThumbCardView *s = ws;
        if (s && s.imageGeneration == gen) { if (fbytes) s.fileBytes = fbytes; [s setSourceCGImage:img cover:cov hover:hov]; }
        CGImageRelease(img); if (cov) CGImageRelease(cov); if (hov) CGImageRelease(hov);
    });
}
- (void)loadMediaAsync {
    if (self.filePath.length == 0) return;
    uint64_t gen = ++self.imageGeneration, kind = self.kind;
    NSString *path = [self.filePath copy]; __weak ThumbCardView *ws = self;
    dispatch_async(thumbLoadQueue(), ^{ @autoreleasepool {
        struct stat st; const char *fs = path.fileSystemRepresentation;
        if (!fs || lstat(fs, &st) != 0 || !S_ISREG(st.st_mode)) return;
        uint64_t fb = st.st_size > 0 ? (uint64_t)st.st_size : 0u;
        NSURL *url = [NSURL fileURLWithPath:path];
        if (kind != 1) {
            CGImageRef img = createDecodedThumbnail(url); if (!img) return;
            ThumbCardView *s = ws; if (s) [s publishImage:img bytes:fb gen:gen]; else CGImageRelease(img);
            return;
        }
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:url options:nil];
        [asset loadTracksWithMediaType:AVMediaTypeAudio completionHandler:^(NSArray<AVAssetTrack *> *tr, NSError *e) {
            (void)e; BOOL audio = (tr.count > 0);
            dispatch_async(dispatch_get_main_queue(), ^{
                ThumbCardView *s = ws; if (s && s.imageGeneration == gen) { s.hasAudio = audio; s.fileBytes = fb; [s setNeedsDisplay:YES]; }
            });
        }];
        [asset loadTracksWithMediaType:AVMediaTypeVideo completionHandler:^(NSArray<AVAssetTrack *> *tr, NSError *e) {
            (void)e; AVAssetTrack *vt = tr.firstObject;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
            CMTime dt = vt ? vt.timeRange.duration : kCMTimeInvalid;
            if (!CMTIME_IS_NUMERIC(dt) || CMTimeGetSeconds(dt) <= 0.0) dt = asset.duration;
#pragma clang diagnostic pop
            double dur = CMTIME_IS_NUMERIC(dt) ? fmax(0.0, CMTimeGetSeconds(dt)) : 0.0;
            dispatch_async(dispatch_get_main_queue(), ^{
                ThumbCardView *s = ws; if (s && s.imageGeneration == gen) { s.durationSec = dur; s.hasDuration = YES; s.fileBytes = fb; [s setNeedsDisplay:YES]; }
            });
        }];
        AVAssetImageGenerator *g = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
        g.appliesPreferredTrackTransform = YES; g.maximumSize = CGSizeMake(kCardW * 2.0, kCardH * 2.0);
        CMTime z = CMTimeMake(0, 600); g.requestedTimeToleranceBefore = z; g.requestedTimeToleranceAfter = z;
        [g generateCGImageAsynchronouslyForTime:z completionHandler:^(CGImageRef _Nullable image, CMTime at, NSError * _Nullable e) {
            (void)at; (void)e; if (!image) return; CGImageRetain(image);
            dispatch_async(thumbLoadQueue(), ^{ @autoreleasepool {
                ThumbCardView *s = ws; if (s) [s publishImage:image bytes:0 gen:gen]; else CGImageRelease(image);
            } });
        }];
    } });
}
- (void)emit:(uint64_t)a { if (self.onAction) self.onAction(self, a); }
- (void)openClicked:(id)s { (void)s; [self emit:kThumbActOpen]; }
- (void)copyClicked:(id)s { (void)s; [self flashCopied]; [self emit:kThumbActCopy]; }
- (void)pinClicked:(id)s { (void)s; [self emit:kThumbActPin]; }
- (void)playClicked:(id)s { (void)s; if (self.kind == 1) [self emit:kThumbActPlay]; }
- (void)trashClicked:(id)s { (void)s; if (self.deletePending) return; [self emit:kThumbActTrash]; }
- (void)revealClicked:(id)s { (void)s; [self emit:kThumbActReveal]; }
- (void)triggerManualDismiss {
    if (self.deletePending) return;
    if (self.onManualDismiss) self.onManualDismiss(self);
    else if (self.onDismiss) self.onDismiss(self);
}
- (void)dismissClicked:(id)s { (void)s; [self triggerManualDismiss]; }
- (void)moreClicked:(id)s {
    (void)s;
    NSPoint pt = NSMakePoint(self.btnTrailing.frame.origin.x + 8.0, NSMaxY(self.btnTrailing.frame) - 8.0);
    [[self buildMenuFull:NO] popUpMenuPositioningItem:nil atLocation:pt inView:self];
}
@end
