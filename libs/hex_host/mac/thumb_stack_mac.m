#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreImage/CoreImage.h>
#import <CoreMedia/CoreMedia.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import "hex_glass_kit.h"
#import "hex_host.h"
#import <dispatch/dispatch.h>
#import <os/lock.h>
#include <math.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

// Rust Hex's card and targets (screenshot_thumbnail.rs, controls.rs, card/*.rs), with the shared glass's controls.
static const CGFloat kCardW = 204.0, kCardH = 144.0, kCardR = 16.0, kInset = 24.0, kGap = 12.0;
static const CGFloat kCoverScale = 1.3, kCoverBlur = 14.0, kActionBlur = 2.4;
static const CGFloat kTarget = 44.0, kCorner = 2.0, kCornerFace = 28.0, kEditFace = 32.0;
static const CGFloat kCopyW = 96.0, kCopyH = 36.0;
static const NSTimeInterval kAutoCloseSec = 30.0, kCopiedNoteSec = 1.6;
static const NSUInteger kMaxCardsCap = 6;
static const uint64_t kThumbKindFlagTempLease = 1ull << 8;
static const uint64_t kThumbActionDismiss = 7u;
#define kRingN 32
#define kPathCap 4096
typedef struct { uint64_t action; uint32_t len; char path[kPathCap]; } ThumbActionSlot;
static ThumbActionSlot gRing[kRingN];
static uint32_t gHead, gTail, gCount;
static os_unfair_lock gLock = OS_UNFAIR_LOCK_INIT;
static uint64_t gSeq, gClearSeq;
static atomic_bool gThumbAutoClose = false;
static atomic_bool gThumbConfirmDelete = false;
#ifdef HEX_THUMB_TEST
static BOOL (*gThumbConfirmHook)(NSString *path) = NULL;
#endif
static NSString *thumbDeleteLabel(void) {
    return atomic_load_explicit(&gThumbConfirmDelete, memory_order_acquire) ? @"Move to Trash…" : @"Move to Trash";
}
static NSAlert *makeDeleteConfirmAlert(NSString *path) {
    NSAlert *alert = [[NSAlert alloc] init];
    alert.alertStyle = NSAlertStyleWarning;
    alert.messageText = @"Move this file to Trash?";
    alert.informativeText = path.lastPathComponent ?: @"";
    NSButton *trashBtn = [alert addButtonWithTitle:@"Move to Trash"];
    trashBtn.hasDestructiveAction = YES;
    trashBtn.keyEquivalent = @"";
    NSButton *cancelBtn = [alert addButtonWithTitle:@"Cancel"];
    cancelBtn.keyEquivalent = @"\033";
    alert.window.initialFirstResponder = cancelBtn;
    return alert;
}
static BOOL confirmThumbDelete(NSString *path) {
#ifdef HEX_THUMB_TEST
    if (gThumbConfirmHook) return gThumbConfirmHook(path);
#endif
    if (!NSApp) return NO;
    const char *noDlg = getenv("BLOOD_HEX_NO_DIALOG");
    if (noDlg && strcmp(noDlg, "1") == 0) return NO;
    NSAlert *alert = makeDeleteConfirmAlert(path);
    alert.window.level = NSModalPanelWindowLevel;
    [NSApp activate];
    return [alert runModal] == NSAlertFirstButtonReturn;
}
static void thumbEnqueue(uint64_t action, NSString *path, uint64_t token) {
    if (token == 0 || path.length == 0) return;
    const char *utf8 = path.UTF8String;
    NSUInteger byteLen = [path lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
    if (!utf8 || byteLen == 0) return;
    uint64_t n = hex_utf8_safe_prefix(utf8, (uint64_t)byteLen, kPathCap);
    os_unfair_lock_lock(&gLock);
    if (token <= gClearSeq) { os_unfair_lock_unlock(&gLock); return; }
    if (gCount >= kRingN) { gHead = (gHead + 1u) % kRingN; gCount--; }
    ThumbActionSlot *slot = &gRing[gTail];
    slot->action = action; slot->len = (uint32_t)n;
    if (n > 0) memcpy(slot->path, utf8, (size_t)n);
    gTail = (gTail + 1u) % kRingN; gCount++;
    os_unfair_lock_unlock(&gLock);
    hex_mac_wake_ui();
}
static CIContext *sharedCIContext(void) {
    static CIContext *ctx; static dispatch_once_t once;
    dispatch_once(&once, ^{ ctx = [CIContext contextWithOptions:@{kCIContextCacheIntermediates: @NO}]; });
    return ctx;
}
static dispatch_queue_t thumbLoadQueue(void) {
    static dispatch_queue_t q; static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t a = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0);
        q = dispatch_queue_create("com.bloodhex.thumb.load", a);
    });
    return q;
}
static CGRect aspectFitRect(CGFloat sw, CGFloat sh, CGFloat w, CGFloat h) {
    if (sw <= 0.0 || sh <= 0.0 || w <= 0.0 || h <= 0.0) return CGRectZero;
    CGFloat sc = MIN(w / sw, h / sh);
    CGFloat fw = sw * sc, fh = sh * sc;
    return CGRectMake((w - fw) * 0.5, (h - fh) * 0.5, fw, fh);
}
static void renderBlurredVariants(CGImageRef src, CGImageRef *outCover, CGImageRef *outHover) {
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
static CGImageRef createDecodedThumbnail(NSURL *url) {
    CGImageSourceRef src = CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL);
    if (!src) return NULL;
    NSDictionary *opts = @{
        (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
        (__bridge NSString *)kCGImageSourceShouldCacheImmediately: @YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(480),
    };
    CGImageRef img = CGImageSourceCreateThumbnailAtIndex(src, 0, (__bridge CFDictionaryRef)opts);
    CFRelease(src);
    return img;
}
static void drawCGImageFlipped(CGContextRef cg, CGImageRef img, CGRect r) {
    if (!img || r.size.width <= 0.0 || r.size.height <= 0.0) return;
    CGContextSaveGState(cg);
    CGContextTranslateCTM(cg, r.origin.x, r.origin.y + r.size.height);
    CGContextScaleCTM(cg, 1.0, -1.0);
    CGContextDrawImage(cg, CGRectMake(0, 0, r.size.width, r.size.height), img);
    CGContextRestoreGState(cg);
}
static NSString *formatDurationLabel(double seconds) {
    uint64_t ms = seconds > 0.0 ? (uint64_t)llround(seconds * 1000.0) : 0u;
    uint64_t secs = (ms + 999u) / 1000u;
    return [NSString stringWithFormat:@"%llu:%02llu", secs / 60u, secs % 60u];
}
static NSString *formatSizeLabel(uint64_t bytes) {
    double mb = (double)bytes / 1000000.0;
    if (mb < 1.0) return [NSString stringWithFormat:@"%.0f KB", fmax(1.0, ceil((double)bytes / 1000.0))];
    if (mb < 1000.0) return [NSString stringWithFormat:@"%.0f MB", round(mb)];
    return [NSString stringWithFormat:@"%.1f GB", mb / 1000.0];
}
typedef NS_ENUM(NSInteger, ThumbGlyph) {
    ThumbGlyphClose, ThumbGlyphPin, ThumbGlyphCopy, ThumbGlyphCheck, ThumbGlyphPencil,
    ThumbGlyphScissors, ThumbGlyphTrash, ThumbGlyphDots, ThumbGlyphFolder, ThumbGlyphSpeaker,
};
static NSString *thumbSymbol(ThumbGlyph g) {
    switch (g) {
        case ThumbGlyphClose: return @"xmark";
        case ThumbGlyphPin: return @"pin";
        case ThumbGlyphCopy: return @"doc.on.doc";
        case ThumbGlyphCheck: return @"checkmark";
        case ThumbGlyphPencil: return @"pencil";
        case ThumbGlyphScissors: return @"scissors";
        case ThumbGlyphTrash: return @"trash";
        case ThumbGlyphDots: return @"ellipsis";
        case ThumbGlyphFolder: return @"folder";
        case ThumbGlyphSpeaker: return @"speaker.wave.2.fill";
    }
    return @"";
}
static void addMenuItem(NSMenu *m, NSString *t, SEL s, id tgt) { [[m addItemWithTitle:t action:s keyEquivalent:@""] setTarget:tgt]; }

@interface ThumbHitButton : NSButton
@property (nonatomic, copy, nullable) void (^onStateChange)(void);
@property (nonatomic, assign) BOOL pointerInside;
@property (nonatomic, strong, nullable) NSTrackingArea *area;
@end

@implementation ThumbHitButton
- (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }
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
@end

@interface ThumbCardView : NSView <NSDraggingSource, NSMenuDelegate>
@property (nonatomic, copy) NSString *filePath;
@property (nonatomic, assign) uint64_t kind, token, imageGeneration, fileBytes;
@property (nonatomic, assign) double durationSec;
@property (nonatomic, assign) BOOL hasAudio, hasDuration, hovered, copied, menuOpen, dragStarted, deletePending, snapshotMode, forceDark, tempLease;
@property (nonatomic, assign) NSPoint mouseDownPoint;
@property (nonatomic, weak, nullable) NSPanel *panel;
@property (nonatomic, copy, nullable) void (^onAction)(ThumbCardView *, uint64_t);
@property (nonatomic, copy, nullable) void (^onDismiss)(ThumbCardView *);
@property (nonatomic, strong, nullable) NSTimer *idleTimer, *copiedTimer;
@property (nonatomic, strong, nullable) NSTrackingArea *trackingArea;
@property (nonatomic, strong) ThumbHitButton *btnDismiss, *btnPin, *btnCopy, *btnEdit, *btnTrash, *btnTrailing;
- (instancetype)initWithPath:(NSString *)path kind:(uint64_t)kind snapshot:(BOOL)snapshot;
- (void)setSourceCGImage:(CGImageRef)img cover:(CGImageRef)cover hover:(CGImageRef)hover;
- (void)refreshChrome; - (void)updateIdleTimer; - (void)stop;
@end

@implementation ThumbCardView { CGImageRef _srcImage, _coverImage, _hoverImage; }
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
    [self addSubview:b];
    return b;
}
- (void)buildHitButtons {
    BOOL rec = (self.kind == 1);
    CGFloat right = kCardW - kCorner - kTarget, bottom = kCardH - kCorner - kTarget, copyY = (kCardH - 2.0 * kTarget) * 0.5;
    self.btnDismiss = [self makeHitButton:NSMakeRect(kCorner, kCorner, kTarget, kTarget) label:@"Dismiss" action:@selector(dismissClicked:)];
    self.btnPin = [self makeHitButton:NSMakeRect(right, kCorner, kTarget, kTarget) label:@"Pin to screen" action:@selector(pinClicked:)];
    self.btnCopy = [self makeHitButton:NSMakeRect((kCardW - kCopyW) * 0.5, copyY, kCopyW, kTarget) label:@"Copy" action:@selector(copyClicked:)];
    self.btnEdit = [self makeHitButton:NSMakeRect((kCardW - kTarget) * 0.5, copyY + kTarget, kTarget, kTarget)
                                 label:(rec ? @"Open video editor" : @"Annotate") action:@selector(openClicked:)];
    self.btnTrash = [self makeHitButton:NSMakeRect(kCorner, bottom, kTarget, kTarget) label:thumbDeleteLabel() action:@selector(trashClicked:)];
    self.btnTrailing = [self makeHitButton:NSMakeRect(right, bottom, kTarget, kTarget)
                                     label:(rec ? @"Reveal in Finder" : @"More")
                                    action:(rec ? @selector(revealClicked:) : @selector(moreClicked:))];
}
- (BOOL)isActive { return (self.hovered || self.menuOpen) && !self.dragStarted; }
- (void)syncButtons {
    if (self.snapshotMode) return;
    BOOL show = [self isActive], rec = (self.kind == 1);
    self.btnDismiss.hidden = !show; self.btnPin.hidden = !show || rec;
    self.btnCopy.hidden = !show; self.btnEdit.hidden = !show;
    self.btnTrash.hidden = !show; self.btnTrailing.hidden = !show;
    self.btnDismiss.enabled = !self.deletePending;
    self.btnTrash.enabled = !self.deletePending;
    NSString *lbl = self.copied ? @"Copied" : @"Copy";
    self.btnCopy.toolTip = lbl; [self.btnCopy setAccessibilityLabel:lbl];
    NSString *dlbl = thumbDeleteLabel();
    self.btnTrash.toolTip = dlbl; [self.btnTrash setAccessibilityLabel:dlbl];
}
- (void)updateIdleTimer {
    if (self.snapshotMode) return;
    BOOL on = atomic_load_explicit(&gThumbAutoClose, memory_order_acquire);
    // Skip auto-close for non-restorable temporary-lease cards (Hex #4319).
    if (!on || self.tempLease || self.hovered || self.menuOpen || self.dragStarted || self.copied || self.deletePending) {
        [self.idleTimer invalidate]; self.idleTimer = nil; return;
    }
    if (self.idleTimer) return;
    __weak ThumbCardView *ws = self;
    self.idleTimer = [NSTimer timerWithTimeInterval:kAutoCloseSec repeats:NO block:^(NSTimer *t) {
        (void)t; ThumbCardView *s = ws; if (!s) return;
        s.idleTimer = nil;
        if (!atomic_load_explicit(&gThumbAutoClose, memory_order_acquire)) return;
        if (!s.tempLease && !s.hovered && !s.menuOpen && !s.dragStarted && !s.copied && !s.deletePending && s.onDismiss) s.onDismiss(s);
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
    self.imageGeneration++; self.onAction = nil; self.onDismiss = nil;
}
- (void)setHovered:(BOOL)hovered {
    if (_hovered == hovered) return;
    _hovered = hovered; hg_fade(self, 0.14); [self syncButtons]; [self setNeedsDisplay:YES]; [self updateIdleTimer];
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
- (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }
- (void)mouseDown:(NSEvent *)e { self.mouseDownPoint = [self convertPoint:e.locationInWindow fromView:nil]; self.dragStarted = NO; }
- (void)mouseDragged:(NSEvent *)e {
    if (self.dragStarted || self.deletePending || self.filePath.length == 0) return;
    NSPoint p = [self convertPoint:e.locationInWindow fromView:nil];
    CGFloat dx = p.x - self.mouseDownPoint.x, dy = p.y - self.mouseDownPoint.y;
    if (dx * dx + dy * dy < 9.0) return;
    self.dragStarted = YES; [self syncButtons]; [self setNeedsDisplay:YES]; [self updateIdleTimer];
    NSDraggingItem *item = [[NSDraggingItem alloc] initWithPasteboardWriter:[NSURL fileURLWithPath:self.filePath]];
    NSImage *dragImg = _srcImage ? [[NSImage alloc] initWithCGImage:_srcImage size:self.bounds.size]
                                 : [[NSImage alloc] initWithSize:self.bounds.size];
    [item setDraggingFrame:self.bounds contents:dragImg];
    [self beginDraggingSessionWithItems:@[item] event:e source:self];
}
- (void)mouseUp:(NSEvent *)e {
    (void)e; BOOL wasDrag = self.dragStarted; self.dragStarted = NO;
    if (!wasDrag && self.filePath.length > 0) [self emit:1];
}
- (NSDragOperation)draggingSession:(NSDraggingSession *)s sourceOperationMaskForDraggingContext:(NSDraggingContext)c {
    (void)s; (void)c; return NSDragOperationCopy | NSDragOperationMove | NSDragOperationGeneric;
}
- (void)draggingSession:(NSDraggingSession *)s endedAtPoint:(NSPoint)p operation:(NSDragOperation)o {
    (void)s; (void)p; (void)o; self.dragStarted = NO; [self syncButtons]; [self setNeedsDisplay:YES]; [self updateIdleTimer];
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
        if (!rec) addMenuItem(m, @"Pin to Screen", @selector(pinClicked:), self);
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
- (void)menuDidClose:(NSMenu *)m { (void)m; self.menuOpen = NO; [self syncButtons]; [self setNeedsDisplay:YES]; [self updateIdleTimer]; }
- (void)drawCircle:(CGContextRef)cg at:(CGPoint)c side:(CGFloat)side glyph:(ThumbGlyph)g btn:(ThumbHitButton *)btn {
    CGFloat pt = g == ThumbGlyphClose ? 10.5 : g == ThumbGlyphDots ? 13.0 : 12.0;
    hg_draw_puck(cg, c, side, thumbSymbol(g), pt, g == ThumbGlyphClose ? NSFontWeightSemibold : NSFontWeightMedium,
                 (HgTouch){ btn.pointerInside, btn.isHighlighted, 0.0 }, g == ThumbGlyphTrash);
}
- (void)drawCopyPill:(CGContextRef)cg {
    HgTouch at = { self.btnCopy.pointerInside, self.btnCopy.isHighlighted, 0.0 };
    CGFloat k = hg_press_scale(at.press), midY = (kCardH - 2.0 * kTarget) * 0.5 + kTarget * 0.5;
    CGRect r = CGRectMake((kCardW - kCopyW * k) * 0.5, midY - kCopyH * k * 0.5, kCopyW * k, kCopyH * k);
    hg_draw_control(cg, r, r.size.height * 0.5, HG_SOLID, at, YES);
    NSColor *ink = hg_control_ink(HG_SOLID, at, NO, YES);
    NSString *label = self.copied ? @"Copied" : @"Copy";
    CGFloat lw = hg_text_w(label, HG_F_STRONG), x = round((kCardW - (14.0 + 7.0 + lw)) * 0.5);
    hg_draw_symbol(cg, thumbSymbol(self.copied ? ThumbGlyphCheck : ThumbGlyphCopy), 12.0, NSFontWeightSemibold, x + 7.0, midY, self.copied ? hg_rgba(0x1B8F45, 1.0) : ink);
    hg_text(cg, label, HG_F_STRONG, x + 21.0, midY, lw + 1.0, -1, ink);
}
- (void)drawBadge:(CGContextRef)cg {
    BOOL note = self.kind == 2;
    if (!note && (self.kind != 1 || (!self.hasDuration && self.fileBytes == 0 && !self.snapshotMode))) return;
    NSString *lead = note ? @"Annotation" : formatDurationLabel(self.durationSec), *size = !note && self.fileBytes > 0 ? formatSizeLabel(self.fileBytes) : nil;
    BOOL sound = !note && self.hasAudio;
    CGFloat gap = 6.0, px = 8.0, speaker = 13.0, w = hg_text_w(lead, HG_F_BADGE), h = 20.0;
    CGFloat pw = MIN(kCardW - 50.0, 2.0 * px + w + (sound ? speaker + 5.0 : 0.0) + (size ? gap + hg_text_w(size, HG_F_BADGE) : 0.0));
    CGRect pr = CGRectMake(kCardW - 8.0 - pw, 8.0, pw, h);
    CGFloat x = pr.origin.x + px, mid = CGRectGetMidY(pr);
    hg_fill(cg, pr, h * 0.5, hg_rgba(HG_SMOKE, 0.58));
    if (sound) { hg_draw_symbol(cg, thumbSymbol(ThumbGlyphSpeaker), 9.0, NSFontWeightMedium, x + speaker * 0.5, mid, hg_white(HG_INK)); x += speaker + 5.0; }
    hg_text(cg, lead, HG_F_BADGE, x, mid, w + 1.0, -1, hg_white(HG_INK));
    if (size) hg_text(cg, size, HG_F_BADGE, x + w + gap, mid, CGRectGetMaxX(pr) - px - x - w - gap + 1.0, -1, hg_white(HG_INK_2));
}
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
    if (!active) [self drawBadge:cg];
    if (active) {
        BOOL rec = (self.kind == 1);
        CGFloat lC = kCorner + kTarget * 0.5, rC = kCardW - lC, tC = lC, bC = kCardH - lC, cY = (kCardH - 2.0 * kTarget) * 0.5;
        [self drawCircle:cg at:CGPointMake(lC, tC) side:kCornerFace glyph:ThumbGlyphClose btn:self.btnDismiss];
        if (!rec) [self drawCircle:cg at:CGPointMake(rC, tC) side:kCornerFace glyph:ThumbGlyphPin btn:self.btnPin];
        [self drawCopyPill:cg];
        [self drawCircle:cg at:CGPointMake(kCardW * 0.5, cY + kTarget * 1.5) side:kEditFace glyph:rec ? ThumbGlyphScissors : ThumbGlyphPencil btn:self.btnEdit];
        [self drawCircle:cg at:CGPointMake(lC, bC) side:kCornerFace glyph:ThumbGlyphTrash btn:self.btnTrash];
        [self drawCircle:cg at:CGPointMake(rC, bC) side:kCornerFace glyph:rec ? ThumbGlyphFolder : ThumbGlyphDots btn:self.btnTrailing];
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
- (void)openClicked:(id)s { (void)s; [self emit:1]; }
- (void)copyClicked:(id)s { (void)s; [self flashCopied]; [self emit:2]; }
- (void)pinClicked:(id)s { (void)s; [self emit:3]; }
- (void)trashClicked:(id)s { (void)s; if (self.deletePending) return; [self emit:4]; }
- (void)revealClicked:(id)s { (void)s; [self emit:5]; }
- (void)dismissClicked:(id)s { (void)s; if (self.deletePending) return; if (self.onDismiss) self.onDismiss(self); }
- (void)moreClicked:(id)s {
    (void)s;
    NSPoint pt = NSMakePoint(self.btnTrailing.frame.origin.x + 8.0, NSMaxY(self.btnTrailing.frame) - 8.0);
    [[self buildMenuFull:NO] popUpMenuPositioningItem:nil atLocation:pt inView:self];
}
@end
static NSPanel *makeThumbPanel(ThumbCardView *card) {
    NSRect f = NSMakeRect(0, 0, kCardW, kCardH);
    NSPanel *p = [[NSPanel alloc] initWithContentRect:f styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                                              backing:NSBackingStoreBuffered defer:NO];
    p.level = NSFloatingWindowLevel; p.sharingType = NSWindowSharingNone;
    p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorStationary |
                           NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    p.opaque = NO; p.backgroundColor = [NSColor clearColor]; p.hasShadow = YES; p.hidesOnDeactivate = NO;
    p.becomesKeyOnlyIfNeeded = YES; p.releasedWhenClosed = NO; p.animationBehavior = NSWindowAnimationBehaviorNone;
    p.acceptsMouseMovedEvents = YES; p.ignoresMouseEvents = NO;
    card.frame = f; p.contentView = card; card.panel = p;
    return p;
}

@interface ThumbStackManager : NSObject
@property (nonatomic, strong) NSMutableArray<ThumbCardView *> *cards;
@property (nonatomic, assign) uint64_t corner;
@property (nonatomic, assign) BOOL confirmingDelete;
+ (instancetype)shared;
- (void)pushPath:(NSString *)path kind:(uint64_t)kind corner:(uint64_t)corner token:(uint64_t)token;
- (void)clearUpTo:(uint64_t)clearSeq; - (void)syncAutoClose; - (void)syncConfirmDelete;
- (void)resolveDeleteForPath:(NSString *)path deleted:(BOOL)deleted;
@end

@implementation ThumbStackManager
+ (instancetype)shared { static ThumbStackManager *s; static dispatch_once_t o; dispatch_once(&o, ^{ s = [self new]; }); return s; }
- (instancetype)init { if ((self = [super init])) _cards = [NSMutableArray array]; return self; }
- (NSRect)visibleFrame { NSScreen *s = [NSScreen mainScreen] ?: NSScreen.screens.firstObject; return s ? s.visibleFrame : NSMakeRect(0, 0, 1280, 800); }
// Preserves Blood Hex CapsuleCorner.code(): 0=TopLeft, 1=TopRight, 2=BottomLeft, 3=BottomRight.
- (NSRect)frameForIndex:(NSUInteger)i {
    NSRect vf = [self visibleFrame];
    BOOL left = (self.corner == 0 || self.corner == 2), top = (self.corner == 0 || self.corner == 1);
    CGFloat x = left ? NSMinX(vf) + kInset : NSMaxX(vf) - kInset - kCardW;
    CGFloat y = top ? NSMaxY(vf) - kInset - kCardH - (CGFloat)i * (kCardH + kGap) : NSMinY(vf) + kInset + (CGFloat)i * (kCardH + kGap);
    return NSMakeRect(round(x), round(y), kCardW, kCardH);
}
- (void)trimToFit {
    CGFloat room = NSHeight([self visibleFrame]) - 2.0 * kInset;
    NSUInteger maxFit = room >= kCardH ? (NSUInteger)floor((room + kGap) / (kCardH + kGap)) : 1;
    if (maxFit > kMaxCardsCap) maxFit = kMaxCardsCap;
    if (maxFit < 1) maxFit = 1;
    while (self.cards.count > maxFit) {
        ThumbCardView *evicted = self.cards.lastObject;
        if (evicted.tempLease) thumbEnqueue(kThumbActionDismiss, evicted.filePath, evicted.token);
        [self destroyCard:evicted];
        [self.cards removeLastObject];
    }
}
- (void)pushPath:(NSString *)path kind:(uint64_t)kind corner:(uint64_t)corner token:(uint64_t)token {
    if (!NSApp || path.length == 0) return;
    os_unfair_lock_lock(&gLock); uint64_t cseq = gClearSeq; os_unfair_lock_unlock(&gLock);
    if (token <= cseq) return;
    self.corner = corner & 3u;
    ThumbCardView *card = [[ThumbCardView alloc] initWithPath:path kind:kind snapshot:NO];
    card.token = token; NSPanel *p = makeThumbPanel(card);
    __weak ThumbStackManager *ws = self;
    card.onAction = ^(ThumbCardView *c, uint64_t a) { [ws handleAction:a card:c]; };
    card.onDismiss = ^(ThumbCardView *c) {
        NSString *cp = c.filePath;
        uint64_t ct = c.token;
        BOOL leased = c.tempLease;
        [ws dismissCard:c animated:YES];
        if (leased) thumbEnqueue(kThumbActionDismiss, cp, ct);
    };
    [self.cards insertObject:card atIndex:0]; [self trimToFit];
    NSRect start = [self frameForIndex:0];
    BOOL left = (self.corner == 0 || self.corner == 2), top = (self.corner == 0 || self.corner == 1);
    start.origin.x += left ? -14.0 : 14.0; start.origin.y += top ? 14.0 : -14.0;
    p.alphaValue = 0.0; [p setFrame:start display:NO]; [p orderFrontRegardless];
    NSArray<ThumbCardView *> *all = [self.cards copy];
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
        ctx.duration = 0.36; ctx.timingFunction = hg_springy();
        for (NSUInteger i = 0; i < all.count; i++) {
            NSPanel *w = all[i].panel; if (!w) continue;
            [w.animator setFrame:[self frameForIndex:i] display:YES]; [w.animator setAlphaValue:1.0];
        }
    } completionHandler:nil];
}
- (void)destroyCard:(ThumbCardView *)c { [c stop]; NSPanel *p = c.panel; c.panel = nil; [p orderOut:nil]; [p close]; }
- (void)dismissCard:(ThumbCardView *)c animated:(BOOL)animated {
    NSUInteger idx = [self.cards indexOfObjectIdenticalTo:c]; if (idx == (NSUInteger)NSNotFound) return;
    [self.cards removeObjectAtIndex:idx]; [c stop]; NSPanel *p = c.panel; c.panel = nil;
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
    if (!animated) { for (NSUInteger i = 0; i < all.count; i++) [all[i].panel setFrame:[self frameForIndex:i] display:YES]; return; }
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
        ctx.duration = 0.32; ctx.timingFunction = hg_springy();
        for (NSUInteger i = 0; i < all.count; i++) [all[i].panel.animator setFrame:[self frameForIndex:i] display:YES];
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
    if (action == 4) {
        if (card.deletePending || self.confirmingDelete || path.length == 0) return;
        card.deletePending = YES;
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
- (void)clearUpTo:(uint64_t)clearSeq {
    NSMutableArray<ThumbCardView *> *keep = [NSMutableArray array];
    for (ThumbCardView *c in self.cards) { if (c.token <= clearSeq) [self destroyCard:c]; else [keep addObject:c]; }
    self.cards = keep; [self reflowAnimated:NO];
}
- (void)syncAutoClose { for (ThumbCardView *c in self.cards) [c updateIdleTimer]; }
- (void)syncConfirmDelete { for (ThumbCardView *c in self.cards) [c syncButtons]; }
@end
static void runOnMain(dispatch_block_t blk) {
    if ([NSThread isMainThread]) blk(); else dispatch_async(dispatch_get_main_queue(), blk);
}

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
uint64_t hex_mac_thumb_clear(void) {
    if (!NSApp) return 0;
    os_unfair_lock_lock(&gLock); gHead = gTail = gCount = 0; uint64_t cseq = ++gSeq; gClearSeq = cseq; os_unfair_lock_unlock(&gLock);
    runOnMain(^{ [[ThumbStackManager shared] clearUpTo:cseq]; });
    return 1;
}

#ifdef HEX_PARITY_SNAPSHOT
@interface ThumbSnapStackView : NSView
@end
@implementation ThumbSnapStackView
- (BOOL)isFlipped { return YES; }
@end
NSView *hex_snap_thumb_card(NSImage *image, BOOL is_recording, BOOL has_audio, double duration_sec, uint64_t file_bytes, BOOL hovered, BOOL copied, BOOL dark);
NSView *hex_snap_thumb_stack(NSArray<NSView *> *cards);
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
NSView *hex_snap_thumb_stack(NSArray<NSView *> *cards) {
    if (cards.count == 0) return [[ThumbSnapStackView alloc] initWithFrame:NSZeroRect];
    CGFloat maxW = kCardW, totalH = 0.0;
    for (NSUInteger i = 0; i < cards.count; i++) {
        maxW = MAX(maxW, cards[i].frame.size.width);
        totalH += cards[i].frame.size.height + (i > 0 ? kGap : 0.0);
    }
    ThumbSnapStackView *root = [[ThumbSnapStackView alloc] initWithFrame:NSMakeRect(0, 0, maxW, totalH)];
    root.wantsLayer = YES;
    CGFloat y = 0.0;
    for (NSView *c in cards) {
        c.frame = NSMakeRect(maxW - c.frame.size.width, y, c.frame.size.width, c.frame.size.height);
        [root addSubview:c]; y += c.frame.size.height + kGap;
    }
    return root;
}
#endif