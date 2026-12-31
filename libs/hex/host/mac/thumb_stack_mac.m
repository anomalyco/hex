#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreImage/CoreImage.h>
#import <CoreMedia/CoreMedia.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import "hex_glass_kit.h"
#import "hex_host.h"
#import "thumb_stack_geom.h"
#import "thumb_stack_display.h"
#import "thumb_stack_views.h"
#import "thumb_stack_flight.h"
#import <dispatch/dispatch.h>
#import <os/lock.h>
#include <math.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

// Rust Hex's card and targets (screenshot_thumbnail.rs, controls.rs, card/*.rs), with the shared glass's controls.
// Action ring, delete confirmation, and headless test hook live in thumb_stack_views.h.
static BOOL gSwallowSwipeMomentum = NO;

@interface ThumbCardView : NSView <NSDraggingSource, NSMenuDelegate>
@property (nonatomic, copy) NSString *filePath;
@property (nonatomic, assign) uint64_t kind, token, imageGeneration, fileBytes, corner;
@property (nonatomic, assign) double durationSec;
@property (nonatomic, assign) BOOL hasAudio, hasDuration, hovered, copied, menuOpen, dragStarted, deletePending, swipeActive, snapshotMode, forceDark, tempLease, editorOpen, focused;
@property (nonatomic, assign) CGFloat swipeOffset;
@property (nonatomic, assign) NSPoint mouseDownPoint;
@property (nonatomic, assign) NSRect restFrame;
@property (nonatomic, weak, nullable) NSPanel *panel;
@property (nonatomic, copy, nullable) void (^onAction)(ThumbCardView *, uint64_t);
@property (nonatomic, copy, nullable) void (^onDismiss)(ThumbCardView *);
@property (nonatomic, copy, nullable) void (^onManualDismiss)(ThumbCardView *);
@property (nonatomic, strong, nullable) NSTimer *idleTimer, *copiedTimer;
@property (nonatomic, strong, nullable) NSTrackingArea *trackingArea;
@property (nonatomic, strong) ThumbHitButton *btnDismiss, *btnTopRight, *btnCopy, *btnEdit, *btnTrash, *btnTrailing;
- (instancetype)initWithPath:(NSString *)path kind:(uint64_t)kind snapshot:(BOOL)snapshot;
- (void)setSourceCGImage:(CGImageRef)img cover:(CGImageRef)cover hover:(CGImageRef)hover;
- (void)refreshChrome; - (void)updateIdleTimer; - (void)cancelSwipeAnimated:(BOOL)animated; - (void)stop;
- (BOOL)hasFocus;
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
    self.btnTrash = [self makeHitButton:lay.trashHit label:thumbDeleteLabel() action:@selector(trashClicked:)];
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
    NSString *dlbl = thumbDeleteLabel();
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
    BOOL on = atomic_load_explicit(&gThumbAutoClose, memory_order_acquire);
    // Skip auto-close for non-restorable temporary-lease cards (Hex #4319), editor-open cards, and keyboard focus.
    if (!on || self.tempLease || self.editorOpen || [self hasFocus] || self.hovered || self.menuOpen || self.dragStarted || self.copied || self.deletePending || self.swipeActive || fabs(self.swipeOffset) > 0.0) {
        [self.idleTimer invalidate]; self.idleTimer = nil; return;
    }
    if (self.idleTimer) return;
    __weak ThumbCardView *ws = self;
    self.idleTimer = [NSTimer timerWithTimeInterval:kAutoCloseSec repeats:NO block:^(NSTimer *t) {
        (void)t; ThumbCardView *s = ws; if (!s) return;
        s.idleTimer = nil;
        if (!atomic_load_explicit(&gThumbAutoClose, memory_order_acquire)) return;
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
    NSMenuItem *ti = [m addItemWithTitle:thumbDeleteLabel() action:@selector(trashClicked:) keyEquivalent:@""];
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
    CGImageRef cov = NULL, hov = NULL; renderBlurredVariants(img, &cov, &hov);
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
@interface ThumbStackManager : NSObject
@property (nonatomic, strong) NSMutableArray<ThumbCardView *> *cards;
@property (nonatomic, assign) uint64_t corner, stackOrder, displayID;
@property (nonatomic, assign) BOOL confirmingDelete;
@property (nonatomic, strong, nullable) NSPanel *hintPanel;
@property (nonatomic, strong, nullable) NSTimer *hintTimer;
+ (instancetype)shared;
- (void)pushPath:(NSString *)path kind:(uint64_t)kind corner:(uint64_t)corner token:(uint64_t)token;
- (void)setTargetDisplay:(uint64_t)did;
- (void)clearUpTo:(uint64_t)clearSeq; - (void)syncAutoClose; - (void)syncConfirmDelete;
- (void)resolveDeleteForPath:(NSString *)path deleted:(BOOL)deleted;
- (void)dismissPath:(NSString *)path;
- (void)setEditorOpen:(BOOL)open forPath:(NSString *)path;
- (void)syncStackOrder; - (void)showHint:(NSString *)text;
@end

@implementation ThumbStackManager
+ (instancetype)shared { static ThumbStackManager *s; static dispatch_once_t o; dispatch_once(&o, ^{ s = [self new]; }); return s; }
- (instancetype)init {
    if ((self = [super init])) {
        _cards = [NSMutableArray array];
        _stackOrder = atomic_load_explicit(&gThumbStackOrder, memory_order_acquire);
        _displayID = atomic_load_explicit(&gThumbTargetDid, memory_order_acquire);
        [[NSNotificationCenter defaultCenter] addObserver:self
                                                 selector:@selector(screensDidChange:)
                                                     name:NSApplicationDidChangeScreenParametersNotification
                                                   object:nil];
    }
    return self;
}
- (void)dealloc {
    [[NSNotificationCenter defaultCenter] removeObserver:self];
}
- (void)screensDidChange:(NSNotification *)note {
    (void)note;
    if (self.cards.count == 0) return;
    [self trimToFit];
    [self reflowAnimated:NO];
}
- (void)setTargetDisplay:(uint64_t)did {
    uint64_t resolved = did;
    if (resolved == 0u) {
        NSScreen *s = thumbResolveScreen(0u, YES);
        resolved = s ? thumbScreenDid(s) : 0u;
    }
    if (self.displayID == resolved) return;
    self.displayID = resolved;
    if (self.cards.count > 0) {
        [self trimToFit];
        [self reflowAnimated:NO];
    }
}
- (NSRect)visibleFrame {
    NSScreen *s = thumbResolveScreen(self.displayID, self.displayID == 0u);
    return s ? s.visibleFrame : NSMakeRect(0, 0, 1280, 800);
}
- (NSRect)frameForIndex:(NSUInteger)i {
    NSUInteger slot = thumbSlotIndex(i, self.cards.count, self.stackOrder);
    return thumbFrameForSlot([self visibleFrame], self.corner, slot);
}
- (void)trimToFit {
    NSUInteger maxFit = thumbMaxFitForHeight(NSHeight([self visibleFrame]));
    while (self.cards.count > maxFit) {
        NSUInteger evict = self.cards.count - 1u;
        for (NSUInteger k = self.cards.count; k > 0; k--) {
            ThumbCardView *c = self.cards[k - 1u];
            if (!c.dragStarted && !c.menuOpen && !c.swipeActive && !c.deletePending && !c.editorOpen && ![c hasFocus]) { evict = k - 1u; break; }
        }
        ThumbCardView *evicted = self.cards[evict];
        if (evicted.tempLease) thumbEnqueue(kThumbActDismiss, evicted.filePath, evicted.token);
        [self destroyCard:evicted];
        [self.cards removeObjectAtIndex:evict];
    }
}
- (void)pushPath:(NSString *)path kind:(uint64_t)kind corner:(uint64_t)corner token:(uint64_t)token {
    if (!NSApp || path.length == 0) return;
    os_unfair_lock_lock(&gLock); uint64_t cseq = gClearSeq; os_unfair_lock_unlock(&gLock);
    if (token <= cseq) return;
    self.corner = corner & 3u;
    self.stackOrder = atomic_load_explicit(&gThumbStackOrder, memory_order_acquire);
    ThumbCardView *card = [[ThumbCardView alloc] initWithPath:path kind:kind snapshot:NO];
    card.token = token; card.corner = self.corner; NSPanel *p = makeThumbCardPanel(card); card.panel = p;
    __weak ThumbStackManager *ws = self;
    card.onAction = ^(ThumbCardView *c, uint64_t a) { [ws handleAction:a card:c]; };
    card.onDismiss = ^(ThumbCardView *c) {
        NSString *cp = c.filePath; uint64_t tok = c.token; BOOL leased = c.tempLease;
        [ws dismissCard:c animated:YES];
        if (leased) thumbEnqueue(kThumbActDismiss, cp, tok);
    };
    card.onManualDismiss = ^(ThumbCardView *c) {
        NSString *cp = c.filePath; uint64_t tok = c.token;
        [ws dismissCard:c animated:YES];
        thumbEnqueue(kThumbActDismiss, cp, tok);
    };
    [self.cards insertObject:card atIndex:0]; [self trimToFit];
    BOOL placed = tsf_place_incoming_card(path, kind, self.corner, [self frameForIndex:0], p, [card isDark]);
    NSArray<ThumbCardView *> *all = [self.cards copy];
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
        ctx.duration = 0.36; ctx.timingFunction = hg_springy();
        for (NSUInteger i = 0; i < all.count; i++) {
            NSRect target = [self frameForIndex:i];
            all[i].corner = self.corner; all[i].restFrame = target;
            if (i == 0 && placed) continue;
            NSPanel *w = all[i].panel; if (!w) continue;
            [w.animator setFrame:target display:YES]; [w.animator setAlphaValue:1.0];
        }
    } completionHandler:nil];
}
- (void)destroyCard:(ThumbCardView *)c { [c stop]; NSPanel *p = c.panel; c.panel = nil; tsf_cancel_for_panel(p); [p orderOut:nil]; [p close]; }
- (void)dismissCard:(ThumbCardView *)c animated:(BOOL)animated {
    NSUInteger idx = [self.cards indexOfObjectIdenticalTo:c]; if (idx == (NSUInteger)NSNotFound) return;
    [self.cards removeObjectAtIndex:idx]; [c stop]; NSPanel *p = c.panel; c.panel = nil; tsf_cancel_for_panel(p);
    if (!animated || !p) { [p orderOut:nil]; [p close]; [self reflowAnimated:animated]; return; }
    NSRect target = p.frame; target.origin.x += (self.corner == 0 || self.corner == 2) ? -14.0 : 14.0;
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
        ctx.duration = 0.18; ctx.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseIn];
        [p.animator setAlphaValue:0.0]; [p.animator setFrame:target display:YES];
    } completionHandler:^{ [p orderOut:nil]; [p close]; }];
    [self reflowAnimated:YES];
}
- (void)reflowAnimated:(BOOL)animated {
    NSArray<ThumbCardView *> *all = [self.cards copy]; if (all.count == 0) return;
    if (!animated || hg_reduce_motion()) {
        for (NSUInteger i = 0; i < all.count; i++) {
            NSRect target = [self frameForIndex:i];
            all[i].corner = self.corner; all[i].restFrame = target;
            [all[i].panel setFrame:target display:YES];
        }
        return;
    }
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
        ctx.duration = 0.32; ctx.timingFunction = hg_springy();
        for (NSUInteger i = 0; i < all.count; i++) {
            NSRect target = [self frameForIndex:i];
            all[i].corner = self.corner; all[i].restFrame = target;
            [all[i].panel.animator setFrame:target display:YES];
        }
    } completionHandler:nil];
}
- (BOOL)isCardLive:(ThumbCardView *)card token:(uint64_t)tok {
    os_unfair_lock_lock(&gLock); uint64_t cseq = gClearSeq; os_unfair_lock_unlock(&gLock);
    return tok > cseq && card.token == tok && [self.cards indexOfObjectIdenticalTo:card] != (NSUInteger)NSNotFound;
}
- (void)restorePendingCard:(ThumbCardView *)card {
    card.deletePending = NO;
    [card syncButtons];
    [card setNeedsDisplay:YES];
    [card updateIdleTimer];
}
- (void)finishConfirmDeleteForCard:(ThumbCardView *)card path:(NSString *)path token:(uint64_t)tok {
    if (![self isCardLive:card token:tok]) { self.confirmingDelete = NO; return; }
    BOOL confirmed = confirmThumbDelete(path);
    self.confirmingDelete = NO;
    if (![self isCardLive:card token:tok]) return;
    if (confirmed) thumbEnqueue(4, path, tok);
    else [self restorePendingCard:card];
}
- (void)handleAction:(uint64_t)action card:(ThumbCardView *)card {
    NSString *path = card.filePath; uint64_t tok = card.token;
    if (action == kThumbActTrash) {
        if (card.deletePending || self.confirmingDelete || path.length == 0) return;
        card.deletePending = YES;
        [card cancelSwipeAnimated:NO];
        [card syncButtons];
        [card setNeedsDisplay:YES];
        [card updateIdleTimer];
        if (atomic_load_explicit(&gThumbConfirmDelete, memory_order_acquire)) {
            self.confirmingDelete = YES;
            __weak ThumbStackManager *ws = self;
            dispatch_async(dispatch_get_main_queue(), ^{
                [ws finishConfirmDeleteForCard:card path:path token:tok];
            });
            return;
        }
        thumbEnqueue(4, path, tok);
        return;
    }
    thumbEnqueue(action, path, tok);
}
- (void)resolveDeleteForPath:(NSString *)path deleted:(BOOL)deleted {
    if (path.length == 0) return;
    for (ThumbCardView *c in self.cards) {
        if (c.deletePending && [c.filePath isEqualToString:path]) {
            if (deleted) [self dismissCard:c animated:YES];
            else [self restorePendingCard:c];
            return;
        }
    }
}
- (void)closeHint {
    [self.hintTimer invalidate]; self.hintTimer = nil;
    NSPanel *hp = self.hintPanel; self.hintPanel = nil;
    [hp orderOut:nil]; [hp close];
}
- (void)showHint:(NSString *)text {
    if (!NSApp || text.length == 0) return;
    [self closeHint];
    NSPanel *hp = makeThumbHintPanel(text, [self visibleFrame], self.corner);
    self.hintPanel = hp;
    hp.alphaValue = hg_reduce_motion() ? 1.0 : 0.0;
    [hp orderFrontRegardless];
    if (!hg_reduce_motion()) {
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
            ctx.duration = 0.16; [hp.animator setAlphaValue:1.0];
        } completionHandler:nil];
    }
    __weak ThumbStackManager *ws = self;
    self.hintTimer = [NSTimer timerWithTimeInterval:kDismissHintSec repeats:NO block:^(NSTimer *t) {
        (void)t; ThumbStackManager *s = ws; if (!s || s.hintPanel != hp) return;
        s.hintTimer = nil; s.hintPanel = nil;
        if (hg_reduce_motion()) { [hp orderOut:nil]; [hp close]; return; }
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
            ctx.duration = 0.22; [hp.animator setAlphaValue:0.0];
        } completionHandler:^{ [hp orderOut:nil]; [hp close]; }];
    }];
    [[NSRunLoop mainRunLoop] addTimer:self.hintTimer forMode:NSRunLoopCommonModes];
}
- (void)clearUpTo:(uint64_t)clearSeq {
    NSMutableArray<ThumbCardView *> *keep = [NSMutableArray array];
    for (ThumbCardView *c in self.cards) { if (c.token <= clearSeq) [self destroyCard:c]; else [keep addObject:c]; }
    self.cards = keep; tsf_cancel_all(); [self closeHint]; [self reflowAnimated:NO];
}
- (void)dismissPath:(NSString *)path {
    for (ThumbCardView *c in [self.cards copy]) {
        if (c.deletePending || ![c.filePath isEqualToString:path]) continue;
        NSString *cp = c.filePath; uint64_t tok = c.token; BOOL leased = c.tempLease;
        [self dismissCard:c animated:YES];
        if (leased) thumbEnqueue(kThumbActDismiss, cp, tok);
    }
}
- (void)setEditorOpen:(BOOL)open forPath:(NSString *)path {
    BOOL all = (path.length == 0);
    for (ThumbCardView *c in self.cards) {
        if (!all && ![c.filePath isEqualToString:path]) continue;
        c.editorOpen = open;
        [c updateIdleTimer];
    }
}
- (void)syncAutoClose { for (ThumbCardView *c in self.cards) [c updateIdleTimer]; }
- (void)syncConfirmDelete { for (ThumbCardView *c in self.cards) [c syncButtons]; }
- (void)syncStackOrder {
    uint64_t next = atomic_load_explicit(&gThumbStackOrder, memory_order_acquire);
    if (self.stackOrder == next) return;
    self.stackOrder = next;
    for (ThumbCardView *c in self.cards) [c cancelSwipeAnimated:NO];
    [self reflowAnimated:YES];
}
@end

uint64_t hex_mac_thumb_push(const uint8_t *path, uint64_t path_len, uint64_t kind, uint64_t corner) {
    if (!NSApp || !path || path_len == 0 || path_len > kPathCap || memchr(path, 0, (size_t)path_len) != NULL) return 0;
    NSString *ps = [[NSString alloc] initWithBytes:path length:(NSUInteger)path_len encoding:NSUTF8StringEncoding];
    if (!ps) return 0;
    os_unfair_lock_lock(&gLock); uint64_t token = ++gSeq; os_unfair_lock_unlock(&gLock);
    runOnMain(^{ [[ThumbStackManager shared] pushPath:ps kind:kind corner:corner token:token]; });
    return token;
}
uint64_t hex_mac_thumb_poll(uint64_t *out_action, uint64_t action_cap, uint8_t *out_path, uint64_t out_cap) {
    if (out_action && action_cap >= 1) out_action[0] = 0;
    os_unfair_lock_lock(&gLock);
    if (gCount == 0) { os_unfair_lock_unlock(&gLock); return 0; }
    ThumbActionSlot slot = gRing[gHead]; gHead = (gHead + 1u) % kRingN; gCount--;
    os_unfair_lock_unlock(&gLock);
    if (out_action && action_cap >= 1) out_action[0] = slot.action;
    if (!out_path || out_cap == 0 || slot.len == 0) return 0;
    uint64_t n = hex_utf8_safe_prefix(slot.path, slot.len, out_cap);
    if (n > 0) memcpy(out_path, slot.path, (size_t)n);
    return n;
}
uint64_t hex_mac_thumb_set_auto_close(uint64_t enabled) {
    atomic_store_explicit(&gThumbAutoClose, enabled != 0, memory_order_release);
    if (NSApp) runOnMain(^{ [[ThumbStackManager shared] syncAutoClose]; });
    return 1;
}
uint64_t hex_mac_thumb_set_confirm_delete(uint64_t enabled) {
    atomic_store_explicit(&gThumbConfirmDelete, enabled != 0, memory_order_release);
    if (NSApp) runOnMain(^{ [[ThumbStackManager shared] syncConfirmDelete]; });
    return 1;
}
uint64_t hex_mac_thumb_resolve_delete(const uint8_t *path, uint64_t path_len, uint64_t deleted) {
    if (!NSApp || !path || path_len == 0 || path_len > kPathCap || memchr(path, 0, (size_t)path_len) != NULL) return 0;
    NSString *ps = [[NSString alloc] initWithBytes:path length:(NSUInteger)path_len encoding:NSUTF8StringEncoding];
    if (!ps) return 0;
    BOOL ok = (deleted != 0);
    runOnMain(^{ [[ThumbStackManager shared] resolveDeleteForPath:ps deleted:ok]; });
    return 1;
}
uint64_t hex_mac_thumb_set_stack_order(uint64_t order) {
    uint64_t norm = (order == kThumbOrderOldestFirst) ? kThumbOrderOldestFirst : kThumbOrderNewestFirst;
    atomic_store_explicit(&gThumbStackOrder, norm, memory_order_release);
    if (NSApp) runOnMain(^{ [[ThumbStackManager shared] syncStackOrder]; });
    return 1;
}
uint64_t hex_mac_thumb_show_hint(const uint8_t *text, uint64_t text_len) {
    if (!NSApp || !text || text_len == 0 || text_len > kHintCap || memchr(text, 0, (size_t)text_len) != NULL) return 0;
    NSString *msg = [[NSString alloc] initWithBytes:text length:(NSUInteger)text_len encoding:NSUTF8StringEncoding];
    if (!msg || msg.length == 0) return 0;
    runOnMain(^{ [[ThumbStackManager shared] showHint:msg]; });
    return 1;
}
uint64_t hex_mac_thumb_set_display(uint64_t did) {
    atomic_store_explicit(&gThumbTargetDid, did, memory_order_release);
    if (NSApp) runOnMain(^{ [[ThumbStackManager shared] setTargetDisplay:did]; });
    return 1;
}
uint64_t hex_mac_thumb_set_editor_open(const uint8_t *path, uint64_t path_len, uint64_t open) {
    if (!NSApp || (!path && path_len > 0) || path_len > kPathCap || (path_len > 0 && memchr(path, 0, (size_t)path_len) != NULL) || (path_len == 0 && open != 0)) return 0;
    if (path_len == 0) { runOnMain(^{ [[ThumbStackManager shared] setEditorOpen:NO forPath:@""]; }); return 1; }
    NSString *ps = [[NSString alloc] initWithBytes:path length:(NSUInteger)path_len encoding:NSUTF8StringEncoding];
    if (!ps) return 0;
    BOOL isOpen = (open != 0);
    runOnMain(^{ [[ThumbStackManager shared] setEditorOpen:isOpen forPath:ps]; });
    return 1;
}
uint64_t hex_mac_thumb_clear(void) {
    if (!NSApp) return 0;
    os_unfair_lock_lock(&gLock); gHead = gTail = gCount = 0; uint64_t cseq = ++gSeq; gClearSeq = cseq; os_unfair_lock_unlock(&gLock);
    runOnMain(^{ [[ThumbStackManager shared] clearUpTo:cseq]; });
    return 1;
}
uint64_t hex_mac_thumb_dismiss(const uint8_t *path, uint64_t path_len) {
    if (!NSApp || !path || path_len == 0 || path_len >= kPathCap || memchr(path, 0, (size_t)path_len) != NULL) return 0;
    NSString *ps = [[NSString alloc] initWithBytes:path length:(NSUInteger)path_len encoding:NSUTF8StringEncoding];
    if (!ps) return 0;
    runOnMain(^{ [[ThumbStackManager shared] dismissPath:ps]; });
    return 1;
}

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_thumb_card(NSImage *image, BOOL is_recording, BOOL has_audio, double duration_sec, uint64_t file_bytes, BOOL hovered, BOOL copied, BOOL dark);
NSView *hex_snap_thumb_card(NSImage *image, BOOL is_recording, BOOL has_audio, double duration_sec, uint64_t file_bytes, BOOL hovered, BOOL copied, BOOL dark) {
    ThumbCardView *v = [[ThumbCardView alloc] initWithPath:@"" kind:(is_recording ? 1u : 0u) snapshot:YES];
    v.forceDark = dark; v.hasAudio = has_audio; v.hasDuration = is_recording;
    v.durationSec = duration_sec; v.fileBytes = file_bytes; v.hovered = hovered; v.copied = copied;
    [v refreshChrome];
    if (image) {
        CGImageRef src = [image CGImageForProposedRect:NULL context:nil hints:nil];
        if (src) {
            CGImageRef cov = NULL, hov = NULL; renderBlurredVariants(src, &cov, &hov);
            [v setSourceCGImage:src cover:cov hover:hov];
            if (cov) CGImageRelease(cov); if (hov) CGImageRelease(hov);
        }
    }
    [v setNeedsDisplay:YES];
    return v;
}
#endif