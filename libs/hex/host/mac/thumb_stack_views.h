// Helper AppKit view declarations and inline drawing/panel helpers for the Quick Access thumbnail stack.
// Implementations live in thumb_stack_card_mac.m (ThumbHitButton) and thumb_stack_mac.m (ThumbHintView).
// - ThumbHitButton: invisible 44 pt hit target that forwards drags past 4 pt to the card
//   without triggering a click, and forwards trackpad scrollWheel: events for swipe-to-dismiss.
// - ThumbHintView / makeThumbHintPanel: subtle, click-through one-time dismiss notice pill.
#pragma once

#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import "hex_glass_kit.h"
#import "hex_host.h"
#import "hex_overlay_sharing.h"
#import "thumb_stack_geom.h"

static inline CGRect aspectFitRect(CGFloat sw, CGFloat sh, CGFloat w, CGFloat h) {
    if (sw <= 0.0 || sh <= 0.0 || w <= 0.0 || h <= 0.0) return CGRectZero;
    CGFloat sc = MIN(w / sw, h / sh);
    CGFloat fw = sw * sc, fh = sh * sc;
    return CGRectMake((w - fw) * 0.5, (h - fh) * 0.5, fw, fh);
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

@interface ThumbHintView : NSView
@property (nonatomic, copy) NSString *text;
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
