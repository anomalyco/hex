// Helper AppKit views for thumb_stack_mac.m (imported only by thumb_stack_mac.m):
// - ThumbHitButton: invisible 44 pt hit target that forwards drags past 4 pt to the card
//   without triggering a click, and forwards trackpad scrollWheel: events for swipe-to-dismiss.
// - ThumbHintView / makeThumbHintPanel: subtle, click-through one-time dismiss notice pill.
#ifndef HEX_THUMB_STACK_VIEWS_H
#define HEX_THUMB_STACK_VIEWS_H

#import <AppKit/AppKit.h>
#import <CoreImage/CoreImage.h>
#import <ImageIO/ImageIO.h>
#import "hex_glass_kit.h"
#import "hex_host.h"
#import "hex_overlay_sharing.h"
#import "thumb_stack_geom.h"
#include <os/lock.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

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
static inline CGRect aspectFitRect(CGFloat sw, CGFloat sh, CGFloat w, CGFloat h) {
    if (sw <= 0.0 || sh <= 0.0 || w <= 0.0 || h <= 0.0) return CGRectZero;
    CGFloat sc = MIN(w / sw, h / sh);
    CGFloat fw = sw * sc, fh = sh * sc;
    return CGRectMake((w - fw) * 0.5, (h - fh) * 0.5, fw, fh);
}
static inline void renderBlurredVariants(CGImageRef src, CGImageRef *outCover, CGImageRef *outHover) {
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
static inline CGImageRef createDecodedThumbnail(NSURL *url) {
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
static inline void drawCGImageFlipped(CGContextRef cg, CGImageRef img, CGRect r) {
    if (!img || r.size.width <= 0.0 || r.size.height <= 0.0) return;
    CGContextSaveGState(cg);
    CGContextTranslateCTM(cg, r.origin.x, r.origin.y + r.size.height);
    CGContextScaleCTM(cg, 1.0, -1.0);
    CGContextDrawImage(cg, CGRectMake(0, 0, r.size.width, r.size.height), img);
    CGContextRestoreGState(cg);
}
static inline void runOnMain(dispatch_block_t blk) {
    if ([NSThread isMainThread]) blk(); else dispatch_async(dispatch_get_main_queue(), blk);
}
static inline NSString *formatDurationLabel(double seconds) {
    uint64_t ms = seconds > 0.0 ? (uint64_t)llround(seconds * 1000.0) : 0u;
    uint64_t secs = (ms + 999u) / 1000u;
    return [NSString stringWithFormat:@"%llu:%02llu", secs / 60u, secs % 60u];
}
static inline NSString *formatSizeLabel(uint64_t bytes) {
    double mb = (double)bytes / 1000000.0;
    if (mb < 1.0) return [NSString stringWithFormat:@"%.0f KB", fmax(1.0, ceil((double)bytes / 1000.0))];
    if (mb < 1000.0) return [NSString stringWithFormat:@"%.0f MB", round(mb)];
    return [NSString stringWithFormat:@"%.1f GB", mb / 1000.0];
}
typedef NS_ENUM(NSInteger, ThumbGlyph) {
    ThumbGlyphClose, ThumbGlyphPin, ThumbGlyphPlay, ThumbGlyphCopy, ThumbGlyphCheck, ThumbGlyphPencil,
    ThumbGlyphScissors, ThumbGlyphTrash, ThumbGlyphDots, ThumbGlyphFolder, ThumbGlyphSpeaker,
};
static inline NSString *thumbSymbol(ThumbGlyph g) {
    switch (g) {
        case ThumbGlyphClose: return @"xmark";
        case ThumbGlyphPin: return @"pin";
        case ThumbGlyphPlay: return @"play";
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
static inline void addMenuItem(NSMenu *m, NSString *t, SEL s, id tgt) { [[m addItemWithTitle:t action:s keyEquivalent:@""] setTarget:tgt]; }
static inline ThumbSwipePhase thumbMapEventPhase(NSEventPhase p) {
    if (p == NSEventPhaseBegan) return ThumbSwipePhaseBegan;
    if (p == NSEventPhaseEnded) return ThumbSwipePhaseEnded;
    if (p == NSEventPhaseCancelled) return ThumbSwipePhaseCancelled;
    return ThumbSwipePhaseChanged;
}

@interface ThumbHitButton : NSButton
@property (nonatomic, copy) void (^onStateChange)(void);
@property (nonatomic, copy) void (^onBeginDrag)(NSEvent *event);
@property (nonatomic, copy) void (^onFocusChange)(BOOL focused);
@property (nonatomic, assign) BOOL pointerInside;
@property (nonatomic, assign) BOOL trackingPress;
@property (nonatomic, assign) BOOL forwardedDrag;
@property (nonatomic, assign) NSPoint downPoint;
@property (nonatomic, strong) NSTrackingArea *area;
@end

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

@interface ThumbHintView : NSView
@property (nonatomic, copy) NSString *text;
@end

@implementation ThumbHintView
- (BOOL)isFlipped { return YES; }
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    CGContextRef cg = [[NSGraphicsContext currentContext] CGContext];
    if (!cg) return;
    CGRect b = self.bounds;
    CGFloat r = b.size.height * 0.5;
    hg_fill(cg, b, r, hg_rgba(HG_SMOKE, 0.84));
    hg_stroke(cg, b, r, 0.5, hg_white(0.18));
    CGFloat padX = 12.0;
    hg_text(cg, self.text ?: @"", HG_F_BADGE, padX, CGRectGetMidY(b),
            fmax(0.0, b.size.width - 2.0 * padX), 0, hg_white(HG_INK));
}
@end

static inline NSPanel *makeThumbHintPanel(NSString *text, NSRect vf, uint64_t corner) {
    CGFloat padX = 12.0;
    CGFloat h = 28.0;
    CGFloat maxW = fmax(120.0, NSWidth(vf) - 2.0 * kInset);
    CGFloat w = fmin(maxW, ceil(hg_text_w(text, HG_F_BADGE)) + 2.0 * padX + 2.0);
    NSRect f = thumbHintFrame(vf, corner, w, h);
    NSPanel *p = [[NSPanel alloc] initWithContentRect:f
                                            styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                                              backing:NSBackingStoreBuffered
                                                defer:NO];
    p.level = NSFloatingWindowLevel;
    hg_overlay_apply_sharing(p);
    p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorStationary |
                           NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    p.opaque = NO;
    p.backgroundColor = [NSColor clearColor];
    p.hasShadow = YES;
    p.hidesOnDeactivate = NO;
    p.releasedWhenClosed = NO;
    p.animationBehavior = NSWindowAnimationBehaviorNone;
    p.ignoresMouseEvents = YES;
    ThumbHintView *v = [[ThumbHintView alloc] initWithFrame:NSMakeRect(0, 0, f.size.width, f.size.height)];
    v.wantsLayer = YES;
    v.text = text;
    p.contentView = v;
    return p;
}

static inline NSPanel *makeThumbCardPanel(NSView *card) {
    NSRect f = NSMakeRect(0, 0, kCardW, kCardH);
    NSPanel *p = [[NSPanel alloc] initWithContentRect:f
                                            styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                                              backing:NSBackingStoreBuffered
                                                defer:NO];
    p.level = NSFloatingWindowLevel;
    hg_overlay_apply_sharing(p);
    p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorStationary |
                           NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    p.opaque = NO;
    p.backgroundColor = [NSColor clearColor];
    p.hasShadow = YES;
    p.hidesOnDeactivate = NO;
    p.becomesKeyOnlyIfNeeded = YES;
    p.releasedWhenClosed = NO;
    p.animationBehavior = NSWindowAnimationBehaviorNone;
    p.acceptsMouseMovedEvents = YES;
    p.ignoresMouseEvents = NO;
    card.frame = f;
    p.contentView = card;
    return p;
}

static inline NSAlert *makeDeleteConfirmAlert(NSString *path) {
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

#define kRingN 32
#define kPathCap 4096
#define kHintCap 512
typedef struct { uint64_t action; uint32_t len; char path[kPathCap]; } ThumbActionSlot;
static ThumbActionSlot gRing[kRingN];
static uint32_t gHead, gTail, gCount;
static os_unfair_lock gLock = OS_UNFAIR_LOCK_INIT;
static uint64_t gSeq, gClearSeq;
static atomic_bool gThumbAutoClose = false;
static atomic_bool gThumbConfirmDelete = false;
static atomic_uint_fast64_t gThumbStackOrder = 0;
static _Atomic uint64_t gThumbTargetDid = 0;
#ifdef HEX_THUMB_TEST
static BOOL (*gThumbConfirmHook)(NSString *path) = NULL;
#endif
static inline NSString *thumbDeleteLabel(void) {
    return atomic_load_explicit(&gThumbConfirmDelete, memory_order_acquire) ? @"Move to Trash…" : @"Move to Trash";
}
static inline void thumbEnqueue(uint64_t action, NSString *path, uint64_t token) {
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
static inline BOOL confirmThumbDelete(NSString *path) {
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

static inline void thumbDrawBadge(CGContextRef cg, uint64_t kind, BOOL hasDuration, double durationSec,
                                  uint64_t fileBytes, BOOL hasAudio, BOOL snapshotMode) {
    BOOL note = (kind == 2);
    if (!note && (kind != 1 || (!hasDuration && fileBytes == 0 && !snapshotMode))) return;
    NSString *lead = note ? @"Annotation" : formatDurationLabel(durationSec);
    NSString *size = !note && fileBytes > 0 ? formatSizeLabel(fileBytes) : nil;
    BOOL sound = !note && hasAudio;
    CGFloat w = hg_text_w(lead, HG_F_BADGE);
    CGFloat contentW = 2.0 * kBadgePadX + w
        + (sound ? kBadgeSpeaker + kBadgeGap : 0.0)
        + (size ? kBadgeGap + kBadgeDot + kBadgeGap + hg_text_w(size, HG_F_BADGE) : 0.0);
    CGRect pr = thumbBadgeRect(kCardW, kCardH, contentW);
    CGFloat x = pr.origin.x + kBadgePadX, mid = CGRectGetMidY(pr);
    hg_fill(cg, pr, kBadgeH * 0.5, hg_rgba(HG_SMOKE, 0.82));
    hg_stroke(cg, pr, kBadgeH * 0.5, 0.5, hg_white(0.16));
    if (sound) {
        hg_draw_symbol(cg, thumbSymbol(ThumbGlyphSpeaker), 9.0, NSFontWeightMedium, x + kBadgeSpeaker * 0.5, mid, hg_white(HG_INK));
        x += kBadgeSpeaker + kBadgeGap;
    }
    hg_text(cg, lead, HG_F_BADGE, x, mid, w + 1.0, -1, hg_white(HG_INK));
    if (size) {
        CGFloat dotX = x + w + kBadgeGap;
        hg_fill(cg, CGRectMake(dotX, mid - kBadgeDot * 0.5, kBadgeDot, kBadgeDot), kBadgeDot * 0.5, hg_white(0.66));
        CGFloat sx = dotX + kBadgeDot + kBadgeGap;
        hg_text(cg, size, HG_F_BADGE, sx, mid, fmax(0.0, CGRectGetMaxX(pr) - kBadgePadX - sx + 1.0), -1, hg_white(HG_INK_2));
    }
}

static inline void thumbDrawCircle(CGContextRef cg, CGPoint c, CGFloat side, ThumbGlyph g, ThumbHitButton *btn) {
    CGFloat pt = g == ThumbGlyphClose ? 10.5 : g == ThumbGlyphDots ? 13.0 : 12.0;
    hg_draw_puck(cg, c, side, thumbSymbol(g), pt, g == ThumbGlyphClose ? NSFontWeightSemibold : NSFontWeightMedium,
                 (HgTouch){ btn.pointerInside, btn.isHighlighted, 0.0 }, g == ThumbGlyphTrash);
}

static inline void thumbDrawCopyPill(CGContextRef cg, CGRect face, ThumbHitButton *btn, BOOL copied) {
    HgTouch at = { btn.pointerInside, btn.isHighlighted, 0.0 };
    CGFloat k = hg_press_scale(at.press), midX = CGRectGetMidX(face), midY = CGRectGetMidY(face);
    CGRect r = CGRectMake(midX - face.size.width * k * 0.5, midY - face.size.height * k * 0.5, face.size.width * k, face.size.height * k);
    hg_draw_control(cg, r, r.size.height * 0.5, HG_SOLID, at, YES);
    NSColor *ink = hg_control_ink(HG_SOLID, at, NO, YES);
    NSString *label = copied ? @"Copied" : @"Copy";
    CGFloat iconW = 14.0, gap = 8.0, lw = hg_text_w(label, HG_F_STRONG);
    CGFloat x = round(midX - (iconW + gap + lw) * 0.5);
    hg_draw_symbol(cg, thumbSymbol(copied ? ThumbGlyphCheck : ThumbGlyphCopy), 12.0, NSFontWeightSemibold, x + iconW * 0.5, midY, copied ? hg_rgba(0x1B8F45, 1.0) : ink);
    hg_text(cg, label, HG_F_STRONG, x + iconW + gap, midY, lw + 1.0, -1, ink);
}

static inline void thumbDrawEditCircle(CGContextRef cg, CGPoint c, ThumbGlyph g, ThumbHitButton *btn) {
    HgTouch at = { btn.pointerInside, btn.isHighlighted, 0.0 };
    CGFloat s = kEditFace * hg_press_scale(at.press);
    CGRect r = CGRectMake(c.x - s * 0.5, c.y - s * 0.5, s, s);
    hg_draw_control(cg, r, s * 0.5, HG_SOLID, at, YES);
    NSColor *ink = hg_control_ink(HG_SOLID, at, NO, YES);
    hg_draw_symbol(cg, thumbSymbol(g), 12.5, NSFontWeightMedium, c.x, c.y, ink);
}

#ifdef HEX_PARITY_SNAPSHOT
@interface ThumbSnapStackView : NSView
@end
@implementation ThumbSnapStackView
- (BOOL)isFlipped { return YES; }
@end
NSView *hex_snap_thumb_stack(NSArray<NSView *> *cards);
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

#endif
