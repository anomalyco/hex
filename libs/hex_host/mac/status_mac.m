#import "hex_host.h"
#import "hex_glass_rim.h"
#include <sys/stat.h>
#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <ImageIO/ImageIO.h>
#import <dispatch/dispatch.h>
#import <stdatomic.h>
#include <stdlib.h>
#include <string.h>

#define STATUS_RING_CAP  16u
#define STATUS_RING_MASK (STATUS_RING_CAP - 1u)

static const CGFloat kRowW = 272.0, kRowH = 40.0, kPillX = 6.0;
static const CGFloat kMenuMinW = 312.0, kSubmenuMinW = 252.0;
static const CGFloat kThumbW = 36.0, kThumbH = 24.0, kBtnSize = 22.0;

@interface HexStatusCtrl : NSObject <NSMenuDelegate> {
@public
    uint32_t             ring[STATUS_RING_CAP];
    atomic_uint_fast32_t w;
    atomic_uint_fast32_t r;
    uint64_t             last_mode;
}
@property (nonatomic, strong) NSStatusItem *item;
@property (nonatomic, strong) NSImage *idleIcon;
@property (nonatomic, strong) NSImage *recordingIcon;
@property (nonatomic, copy) NSString *lastTitle;
@property (nonatomic, assign) BOOL menuOpen;
@property (nonatomic, strong, nullable) NSMenu *pendingMenu;
- (void)pushCmd:(uint32_t)cmd;
- (void)onMenuItem:(id)sender;
@end

@implementation HexStatusCtrl
- (void)pushCmd:(uint32_t)cmd {
    uint32_t wi = atomic_load_explicit(&w, memory_order_relaxed);
    uint32_t ri = atomic_load_explicit(&r, memory_order_acquire);
    if ((wi - ri) < STATUS_RING_CAP) {
        ring[wi & STATUS_RING_MASK] = cmd;
        atomic_store_explicit(&w, wi + 1u, memory_order_release);
        hex_mac_wake_ui();
    }
}
- (void)onMenuItem:(id)sender {
    if ([sender isKindOfClass:[NSMenuItem class]]) {
        NSInteger tag = [(NSMenuItem *)sender tag];
        if (tag > 0) [self pushCmd:(uint32_t)tag];
    }
}
- (void)menuWillOpen:(NSMenu *)menu { (void)menu; self.menuOpen = YES; }
- (void)menuDidClose:(NSMenu *)menu {
    (void)menu;
    self.menuOpen = NO;
    if (self.pendingMenu && self.item) {
        NSMenu *next = self.pendingMenu;
        self.pendingMenu = nil;
        self.item.menu = next;
    }
}
@end

static NSCache<NSString *, NSImage *> *status_thumb_cache(void) {
    static NSCache<NSString *, NSImage *> *cache = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        cache = [[NSCache alloc] init];
        cache.countLimit = 32;
    });
    return cache;
}

static dispatch_queue_t status_thumb_queue(void) {
    static dispatch_queue_t q = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0);
        q = dispatch_queue_create("com.bloodhex.status.thumbs", attr);
    });
    return q;
}

static NSString * _Nullable status_thumb_cache_key(NSString *path) {
    if (!path || path.length == 0 || path.length > 4096) return nil;
    const char *fs = path.fileSystemRepresentation;
    struct stat st;
    if (!fs || !fs[0] || stat(fs, &st) != 0 || !S_ISREG(st.st_mode)) return nil;
    return [NSString stringWithFormat:@"%lld:%ld:%lld:%@",
        (long long)st.st_mtimespec.tv_sec, st.st_mtimespec.tv_nsec, (long long)st.st_size, path];
}

static NSImage * _Nullable decode_image_thumb(NSString *path) {
    NSURL *url = [NSURL fileURLWithPath:path];
    CGImageSourceRef src = url ? CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL) : NULL;
    if (!src) return nil;
    NSDictionary *opts = @{
        (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
        (__bridge NSString *)kCGImageSourceShouldCacheImmediately: @YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @72,
    };
    CGImageRef cg = CGImageSourceCreateThumbnailAtIndex(src, 0, (__bridge CFDictionaryRef)opts);
    CFRelease(src);
    if (!cg) return nil;
    size_t w = CGImageGetWidth(cg), h = CGImageGetHeight(cg);
    NSImage *img = (w > 0 && h > 0) ? [[NSImage alloc] initWithCGImage:cg size:NSMakeSize((CGFloat)w, (CGFloat)h)] : nil;
    CGImageRelease(cg);
    return img;
}

static NSRect aspect_fill_crop(NSSize src, NSSize dst) {
    if (src.width <= 0.0 || src.height <= 0.0 || dst.width <= 0.0 || dst.height <= 0.0) return NSZeroRect;
    CGFloat dstAspect = dst.width / dst.height;
    if (src.width / src.height > dstAspect) {
        CGFloat cw = src.height * dstAspect;
        return NSMakeRect((src.width - cw) * 0.5, 0.0, cw, src.height);
    }
    CGFloat ch = src.width / dstAspect;
    return NSMakeRect(0.0, (src.height - ch) * 0.5, src.width, ch);
}

static void draw_recent_thumbnail(NSRect r, NSImage * _Nullable image, BOOL isRecording, BOOL hovered) {
    [NSGraphicsContext saveGraphicsState];
    NSBezierPath *clip = [NSBezierPath bezierPathWithRoundedRect:r xRadius:4.0 yRadius:4.0];
    [clip addClip];
    if (image) {
        NSRect from = aspect_fill_crop(image.size, r.size);
        if (from.size.width > 0.0 && from.size.height > 0.0) {
            [image drawInRect:r fromRect:from operation:NSCompositingOperationSourceOver fraction:1.0 respectFlipped:YES hints:nil];
        }
    } else {
        [(hovered ? [[NSColor whiteColor] colorWithAlphaComponent:0.18] : [NSColor quaternaryLabelColor]) setFill];
        [clip fill];
    }
    if (isRecording) {
        CGFloat cx = r.origin.x + r.size.width * 0.5, cy = r.origin.y + r.size.height * 0.5;
        [[[NSColor blackColor] colorWithAlphaComponent:0.55] setFill];
        [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(cx - 7.0, cy - 7.0, 14.0, 14.0)] fill];
        NSBezierPath *tri = [NSBezierPath bezierPath];
        [tri moveToPoint:NSMakePoint(cx - 2.0, cy - 3.5)];
        [tri lineToPoint:NSMakePoint(cx - 2.0, cy + 3.5)];
        [tri lineToPoint:NSMakePoint(cx + 3.6, cy)];
        [tri closePath];
        [[[NSColor whiteColor] colorWithAlphaComponent:0.95] setFill];
        [tri fill];
    }
    [NSGraphicsContext restoreGraphicsState];
    NSRect bRect = NSMakeRect(r.origin.x + 0.25, r.origin.y + 0.25, r.size.width - 0.5, r.size.height - 0.5);
    NSBezierPath *border = [NSBezierPath bezierPathWithRoundedRect:bRect xRadius:3.75 yRadius:3.75];
    [(hovered ? [[NSColor whiteColor] colorWithAlphaComponent:0.25] : [[NSColor labelColor] colorWithAlphaComponent:0.14]) setStroke];
    border.lineWidth = 0.5;
    [border stroke];
}

static NSButton *make_recent_action_button(NSString *symbol, NSString *label, NSRect frame, id target, SEL action) {
    NSImage *img = [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:label];
    if (img) {
        NSImageSymbolConfiguration *cfg = [NSImageSymbolConfiguration configurationWithPointSize:12.0 weight:NSFontWeightMedium scale:NSImageSymbolScaleMedium];
        img = [img imageWithSymbolConfiguration:cfg] ?: img;
        img.template = YES;
    } else {
        img = [[NSImage alloc] initWithSize:NSMakeSize(14.0, 14.0)];
    }
    NSButton *btn = [NSButton buttonWithImage:img target:target action:action];
    btn.bordered = NO;
    [btn setButtonType:NSButtonTypeMomentaryChange];
    btn.imagePosition = NSImageOnly;
    btn.imageScaling = NSImageScaleProportionallyDown;
    btn.contentTintColor = [NSColor secondaryLabelColor];
    btn.toolTip = label;
    btn.accessibilityLabel = label;
    btn.frame = frame;
    btn.autoresizingMask = NSViewMinXMargin;
    return btn;
}

@interface HexRecentCaptureRowView : NSView
@property (nonatomic, weak, nullable) HexStatusCtrl *ctrl;
@property (nonatomic, assign) uint32_t copyTag, pinTag, rowTag;
@property (nonatomic, assign) BOOL isRecording, hovered, triggered;
@property (nonatomic, assign) int hoveredBtn; // 0=none, 1=copy, 2=pin
@property (nonatomic, copy) NSString *titleText, *metaText;
@property (nonatomic, strong, nullable) NSImage *thumbnail;
@property (nonatomic, strong) NSButton *btnCopy;
@property (nonatomic, strong, nullable) NSButton *btnPin;
@end

static void deliver_row_thumb(__weak HexRecentCaptureRowView *weakSelf, NSImage *img) {
    dispatch_async(dispatch_get_main_queue(), ^{
        HexRecentCaptureRowView *v = weakSelf;
        if (!v) return;
        v.thumbnail = img;
        [v setNeedsDisplay:YES];
    });
}

@implementation HexRecentCaptureRowView
- (instancetype)initWithCtrl:(HexStatusCtrl *)ctrl tags:(const uint32_t[3])tags
                 isRecording:(BOOL)isRecording path:(NSString *)path
                       title:(NSString *)title meta:(NSString *)meta {
    self = [super initWithFrame:NSMakeRect(0.0, 0.0, kRowW, kRowH)];
    if (!self) return nil;
    _ctrl = ctrl;
    _copyTag = tags[0]; _pinTag = tags[1]; _rowTag = tags[2];
    _isRecording = isRecording;
    _titleText = [title copy] ?: @"";
    _metaText = [meta copy] ?: @"";
    self.autoresizingMask = NSViewWidthSizable;
    [self setAccessibilityRole:NSAccessibilityMenuItemRole];
    [self setAccessibilityLabel:[NSString stringWithFormat:@"%@, %@", _titleText, _metaText]];

    CGFloat btnY = (kRowH - kBtnSize) * 0.5;
    CGFloat copyX = kRowW - kPillX - 6.0 - kBtnSize;
    _btnCopy = make_recent_action_button(@"doc.on.doc", @"Copy", NSMakeRect(copyX, btnY, kBtnSize, kBtnSize), self, @selector(onCopy:));
    [self addSubview:_btnCopy];
    if (_pinTag > 0) {
        _btnPin = make_recent_action_button(@"pin", @"Pin to screen", NSMakeRect(copyX - 4.0 - kBtnSize, btnY, kBtnSize, kBtnSize), self, @selector(onPin:));
        [self addSubview:_btnPin];
    }
    NSTrackingAreaOptions opts = NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved | NSTrackingActiveAlways | NSTrackingInVisibleRect;
    [self addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect options:opts owner:self userInfo:nil]];
    [self loadThumbnailForPath:path];
    return self;
}

- (void)loadThumbnailForPath:(NSString *)path {
    NSString *key = status_thumb_cache_key(path);
    if (!key) return;
    NSCache<NSString *, NSImage *> *cache = status_thumb_cache();
    NSImage *cached = [cache objectForKey:key];
    if (cached) { self.thumbnail = cached; return; }
    NSString *pathCopy = [path copy];
    BOOL isRec = self.isRecording;
    __weak HexRecentCaptureRowView *weakSelf = self;
    dispatch_async(status_thumb_queue(), ^{
        @autoreleasepool {
            if (!weakSelf) return;
            NSImage *again = [cache objectForKey:key];
            if (again) { deliver_row_thumb(weakSelf, again); return; }
            if (!isRec) {
                NSImage *img = decode_image_thumb(pathCopy);
                if (img) { [cache setObject:img forKey:key]; deliver_row_thumb(weakSelf, img); }
                return;
            }
            NSURL *url = [NSURL fileURLWithPath:pathCopy];
            if (!url) return;
            AVAssetImageGenerator *gen = [AVAssetImageGenerator assetImageGeneratorWithAsset:[AVURLAsset URLAssetWithURL:url options:nil]];
            gen.appliesPreferredTrackTransform = YES;
            gen.maximumSize = CGSizeMake(72.0, 48.0);
            gen.requestedTimeToleranceBefore = kCMTimeZero;
            gen.requestedTimeToleranceAfter = kCMTimePositiveInfinity;
            [gen generateCGImageAsynchronouslyForTime:CMTimeMake(0, 600)
                                    completionHandler:^(CGImageRef _Nullable cg, CMTime at, NSError * _Nullable err) {
                (void)gen; (void)at; (void)err;
                @autoreleasepool {
                    if (!cg) return;
                    NSSize sz = NSMakeSize((CGFloat)CGImageGetWidth(cg), (CGFloat)CGImageGetHeight(cg));
                    if (sz.width <= 0.0 || sz.height <= 0.0) return;
                    NSImage *img = [[NSImage alloc] initWithCGImage:cg size:sz];
                    [cache setObject:img forKey:key];
                    deliver_row_thumb(weakSelf, img);
                }
            }];
        }
    });
}

- (BOOL)isFlipped { return YES; }

- (void)viewDidMoveToWindow {
    [super viewDidMoveToWindow];
    self.triggered = NO;
    [self setHover:NO button:0];
}

- (int)buttonAtPoint:(NSPoint)pt {
    if (NSPointInRect(pt, self.btnCopy.frame)) return 1;
    if (self.btnPin && NSPointInRect(pt, self.btnPin.frame)) return 2;
    return 0;
}

- (void)setHover:(BOOL)hovered button:(int)btn {
    if (self.hovered == hovered && self.hoveredBtn == btn) return;
    self.hovered = hovered;
    self.hoveredBtn = btn;
    NSColor *sel = hovered ? [NSColor alternateSelectedControlTextColor] : nil;
    NSColor *selDim = sel ? [sel colorWithAlphaComponent:0.82] : nil;
    self.btnCopy.contentTintColor = hovered ? (btn == 1 ? sel : selDim) : (btn == 1 ? [NSColor labelColor] : [NSColor secondaryLabelColor]);
    if (self.btnPin) {
        self.btnPin.contentTintColor = hovered ? (btn == 2 ? sel : selDim) : (btn == 2 ? [NSColor labelColor] : [NSColor secondaryLabelColor]);
    }
    [self setNeedsDisplay:YES];
}

- (void)updateHover:(NSEvent *)event {
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    [self setHover:YES button:[self buttonAtPoint:pt]];
}
- (void)mouseEntered:(NSEvent *)event { [self updateHover:event]; }
- (void)mouseMoved:(NSEvent *)event { [self updateHover:event]; }
- (void)mouseExited:(NSEvent *)event { (void)event; [self setHover:NO button:0]; }
- (void)mouseDown:(NSEvent *)event { (void)event; }
- (void)onCopy:(id)sender { (void)sender; [self triggerTag:self.copyTag]; }
- (void)onPin:(id)sender { (void)sender; [self triggerTag:self.pinTag]; }

- (void)mouseUp:(NSEvent *)event {
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    if (!NSPointInRect(pt, self.bounds)) return;
    int btn = [self buttonAtPoint:pt];
    [self triggerTag:(btn == 1 ? self.copyTag : (btn == 2 ? self.pinTag : self.rowTag))];
}

- (void)triggerTag:(uint32_t)tag {
    if (self.triggered) return;
    self.triggered = YES;
    HexStatusCtrl *ctrl = self.ctrl;
    if (ctrl && tag > 0) [ctrl pushCmd:tag];
    [self.enclosingMenuItem.menu cancelTracking];
}

- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    NSRect bounds = self.bounds;
    BOOL hovered = self.hovered;
    if (hovered) {
        NSRect pill = NSMakeRect(kPillX, 1.0, MAX(0.0, bounds.size.width - kPillX * 2.0), MAX(0.0, bounds.size.height - 2.0));
        [[NSColor selectedContentBackgroundColor] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:pill xRadius:6.0 yRadius:6.0] fill];
    }
    NSRect btnFrame = (self.hoveredBtn == 1) ? self.btnCopy.frame : ((self.hoveredBtn == 2 && self.btnPin) ? self.btnPin.frame : NSZeroRect);
    if (btnFrame.size.width > 0.0) {
        [(hovered ? [[NSColor whiteColor] colorWithAlphaComponent:0.22] : [[NSColor labelColor] colorWithAlphaComponent:0.08]) setFill];
        [[NSBezierPath bezierPathWithOvalInRect:btnFrame] fill];
    }
    CGFloat thumbX = kPillX + 8.0;
    draw_recent_thumbnail(NSMakeRect(thumbX, (bounds.size.height - kThumbH) * 0.5, kThumbW, kThumbH), self.thumbnail, self.isRecording, hovered);

    CGFloat textX = thumbX + kThumbW + 8.0;
    CGFloat buttonsLeft = self.btnPin ? self.btnPin.frame.origin.x : self.btnCopy.frame.origin.x;
    CGFloat textW = MAX(0.0, buttonsLeft - 8.0 - textX);
    if (textW > 0.0) {
        NSMutableParagraphStyle *para = [[NSMutableParagraphStyle alloc] init];
        para.lineBreakMode = NSLineBreakByTruncatingTail;
        NSColor *fg = hovered ? [NSColor alternateSelectedControlTextColor] : [NSColor labelColor];
        NSColor *sub = hovered ? [fg colorWithAlphaComponent:0.80] : [NSColor secondaryLabelColor];
        NSStringDrawingOptions dOpts = NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingTruncatesLastVisibleLine;
        NSDictionary *tAttrs = @{ NSFontAttributeName: [NSFont systemFontOfSize:12.5 weight:NSFontWeightMedium], NSForegroundColorAttributeName: fg, NSParagraphStyleAttributeName: para };
        NSDictionary *mAttrs = @{ NSFontAttributeName: [NSFont systemFontOfSize:10.5 weight:NSFontWeightRegular], NSForegroundColorAttributeName: sub, NSParagraphStyleAttributeName: para };
        [self.titleText drawWithRect:NSMakeRect(textX, 5.0, textW, 16.0) options:dOpts attributes:tAttrs context:nil];
        [self.metaText drawWithRect:NSMakeRect(textX, 21.0, textW, 14.0) options:dOpts attributes:mAttrs context:nil];
    }
}
@end

static void apply_menu_symbol(NSMenuItem *mi, NSString * _Nullable symbol, NSString * _Nullable tint) {
    if (!symbol || symbol.length == 0) { mi.image = nil; return; }
    NSImage *img = [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:nil];
    if (!img) return;
    if (tint && [tint isEqualToString:@"red"]) {
        NSImageSymbolConfiguration *cfg = [NSImageSymbolConfiguration configurationWithHierarchicalColor:[NSColor systemRedColor]];
        NSImage *tinted = [img imageWithSymbolConfiguration:cfg];
        if (tinted) { tinted.template = NO; mi.image = tinted; return; }
    }
    img.template = YES;
    mi.image = img;
}

static NSMenuItem *make_item(HexStatusCtrl *ctrl, NSString *title, NSInteger tag,
                             NSString *keyEq, NSEventModifierFlags mods, BOOL enabled, BOOL checked) {
    NSMenuItem *mi = [[NSMenuItem alloc] initWithTitle:title
                                                action:(enabled && tag > 0 ? @selector(onMenuItem:) : nil)
                                         keyEquivalent:(keyEq ? keyEq : @"")];
    mi.tag = tag;
    if (enabled && tag > 0) mi.target = ctrl;
    mi.enabled = enabled;
    if (keyEq && keyEq.length > 0) mi.keyEquivalentModifierMask = mods;
    mi.state = checked ? NSControlStateValueOn : NSControlStateValueOff;
    return mi;
}

static NSString *hex_status_app_name(void) {
    NSBundle *b = [NSBundle mainBundle];
    id n = [b objectForInfoDictionaryKey:@"CFBundleDisplayName"] ?: [b objectForInfoDictionaryKey:@"CFBundleName"];
    return ([n isKindOfClass:[NSString class]] && ((NSString *)n).length > 0) ? (NSString *)n : @"Blood Hex";
}

static NSMenu *build_default_menu(HexStatusCtrl *ctrl) {
    NSString *appName = hex_status_app_name();
    NSMenu *menu = [[NSMenu alloc] initWithTitle:appName];
    menu.autoenablesItems = NO;
    menu.minimumWidth = kMenuMinW;
    menu.delegate = ctrl;
    [menu addItem:make_item(ctrl, @"Paste Last", 5, @"v", NSEventModifierFlagOption | NSEventModifierFlagShift, YES, NO)];
    [menu addItem:[NSMenuItem separatorItem]];
    [menu addItem:make_item(ctrl, @"Settings…", 3, @",", NSEventModifierFlagCommand, YES, NO)];
    [menu addItem:make_item(ctrl, [@"Quit " stringByAppendingString:appName], 4, @"q", NSEventModifierFlagCommand, YES, NO)];
    return menu;
}

static NSURL *bundled_icon_url(NSString *stem) {
    if (stem.length == 0) return nil;
    NSBundle *b = [NSBundle mainBundle];
    NSURL *bundled = [b URLForResource:stem withExtension:@"png" subdirectory:@"icons"];
    if (bundled || [b.bundlePath hasSuffix:@".app"]) return bundled;
    NSString *exeDir = b.executablePath.stringByDeletingLastPathComponent;
    if (exeDir.length == 0) return nil;
    NSString *fname = [stem stringByAppendingString:@".png"];
    for (NSString *rel in @[ @"../Resources/icons", @"../resources/icons", @"resources/icons" ]) {
        NSString *cand = [[[exeDir stringByAppendingPathComponent:rel] stringByAppendingPathComponent:fname] stringByStandardizingPath];
        const char *cs = cand.fileSystemRepresentation;
        struct stat st;
        if (cs && lstat(cs, &st) == 0 && S_ISREG(st.st_mode)) return [NSURL fileURLWithPath:cand];
    }
    return nil;
}

static NSURL *icon_url(const uint8_t *name, uint64_t len) {
    if (!name || !len || len > 32) return nil;
    for (uint64_t i = 0; i < len; i++) {
        if (name[i] < 'a' || name[i] > 'z') return nil;
    }
    return bundled_icon_url([[NSString alloc] initWithBytes:name length:(NSUInteger)len encoding:NSASCIIStringEncoding]);
}

static NSImage *load_menubar_icon(NSString *stem, NSString *fallbackSym, NSString *desc) {
    NSURL *url = bundled_icon_url(stem);
    if (url) {
        NSData *data = [NSData dataWithContentsOfURL:url options:0 error:nil];
        NSImage *img = data ? [[NSImage alloc] initWithData:data] : nil;
        if (img && img.isValid) {
            // 36x36 Retina template PNG rendered at 18x18 pt (matching Rust Hex status_item.rs).
            img.size = NSMakeSize(18.0, 18.0);
            img.template = YES;
            img.accessibilityDescription = desc;
            return img;
        }
    }
    NSImage *sym = [NSImage imageWithSystemSymbolName:fallbackSym accessibilityDescription:desc];
    if (sym) sym.template = YES;
    return sym;
}

uint64_t hex_mac_icon_rgba(const uint8_t *name, uint64_t len, uint64_t side, uint8_t *out, uint64_t cap) {
    if (!out || side == 0 || side > 1024 || cap < 4 * side * side) return 0;
    @autoreleasepool {
        NSURL *url = icon_url(name, len);
        if (!url) return 0;
        NSImage *image = [[NSImage alloc] initWithContentsOfURL:url];
        CGImageRef cg = [image CGImageForProposedRect:NULL context:nil hints:nil];
        if (!cg) return 0;
        CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef ctx = CGBitmapContextCreate(out, side, side, 8, side * 4, cs,
                                                 kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
        CGColorSpaceRelease(cs);
        if (!ctx) return 0;
        CGContextSetInterpolationQuality(ctx, kCGInterpolationHigh);
        CGContextSetBlendMode(ctx, kCGBlendModeCopy);
        CGContextDrawImage(ctx, CGRectMake(0, 0, side, side), cg);
        CGContextRelease(ctx);
        // Core Graphics premultiplies alpha. The shared UI uploader takes straight RGBA.
        for (uint64_t j = 0; j < 4 * side * side; j += 4) {
            unsigned a = out[j + 3];
            if (a && a < 255) {
                for (int k = 0; k < 3; k++) out[j + k] = (uint8_t)MIN(255u, (255u * out[j + k] + a / 2) / a);
            }
        }
        return 1;
    }
}

uint64_t hex_mac_status_set_icon(uint64_t handle, const uint8_t *name, uint64_t len) {
    if (!handle || ![NSThread isMainThread]) return 0;
    @autoreleasepool {
        NSURL *url = icon_url(name, len);
        if (!url) return 0;
        NSImage *image = [[NSImage alloc] initWithContentsOfURL:url];
        if (!image.isValid) return 0;
        NSBundle *b = [NSBundle mainBundle];
        BOOL isDefaultRuby = (len == 4 && memcmp(name, "ruby", 4) == 0);
        BOOL hasCompiledIcon = [b.bundlePath hasSuffix:@".app"] && [b URLForResource:@"Assets" withExtension:@"car"] != nil;
        // Preserve the native compiled Liquid Glass bundle icon for the default Ruby mark;
        // keep the idle menu bar item as the crisp monochrome Hex logo template.
        NSApp.applicationIconImage = (isDefaultRuby && hasCompiledIcon) ? nil : image;
        return 1;
    }
}

uint64_t hex_mac_status_open(void) {
    if (![NSThread isMainThread]) return 0;
    @autoreleasepool {
        // Register before any window is dragged across displays; AppKit caches this default per process.
        static dispatch_once_t winDefaultsOnce;
        dispatch_once(&winDefaultsOnce, ^{
            [[NSUserDefaults standardUserDefaults] registerDefaults:@{@"NSScreenLayoutAdjustOnWindowMove": @NO}];
        });
        HexStatusCtrl *ctrl = [[HexStatusCtrl alloc] init];
        atomic_init(&ctrl->w, 0u);
        atomic_init(&ctrl->r, 0u);
        ctrl->last_mode = UINT64_MAX;
        ctrl.lastTitle = @"";
        NSStatusItem *item = [[NSStatusBar systemStatusBar] statusItemWithLength:NSVariableStatusItemLength];
        ctrl.idleIcon = load_menubar_icon(@"menubar-idle@2x", @"waveform", @"Hex");
        ctrl.recordingIcon = load_menubar_icon(@"menubar-recording@2x", @"record.circle.fill", @"Hex is recording");
        item.button.font = [NSFont monospacedDigitSystemFontOfSize:13.0 weight:NSFontWeightRegular];
        if (ctrl.idleIcon) {
            item.button.image = ctrl.idleIcon;
            item.button.imagePosition = NSImageLeading;
        } else {
            item.button.title = @"Hex";
        }
        item.menu = build_default_menu(ctrl);
        ctrl.item = item;
        [HexGlassRim warm]; // the app has started, and no island is open yet
        return (uint64_t)(uintptr_t)CFBridgingRetain(ctrl);
    }
}

uint64_t hex_mac_status_set_mode(uint64_t handle, uint64_t mode) {
    if (!handle || ![NSThread isMainThread]) return 0;
    HexStatusCtrl *ctrl = (__bridge HexStatusCtrl *)(void *)(uintptr_t)handle;
    if (ctrl->last_mode == mode) return 1u;
    ctrl->last_mode = mode;
    @autoreleasepool {
        NSStatusBarButton *btn = ctrl.item.button;
        if (mode == 6u) {
            if (ctrl.idleIcon) btn.image = ctrl.idleIcon;
            btn.contentTintColor = [NSColor systemRedColor];
            return 1u;
        }
        if (mode == 4u || mode == 1u) {
            btn.image = ctrl.recordingIcon ?: ctrl.idleIcon;
            btn.contentTintColor = nil;
            return 1u;
        }
        if (mode == 5u) {
            NSImage *sym = [NSImage imageWithSystemSymbolName:@"phone.fill" accessibilityDescription:@"Call detected"];
            if (sym) { sym.template = YES; btn.image = sym; }
            btn.contentTintColor = NSColor.controlAccentColor;
            return 1u;
        }
        if (mode == 3u) {
            NSImage *img = [NSImage imageWithSystemSymbolName:@"exclamationmark.triangle" accessibilityDescription:[hex_status_app_name() stringByAppendingString:@" error"]];
            if (img) { img.template = YES; btn.image = img; }
            btn.contentTintColor = [NSColor systemRedColor];
            return 1u;
        }
        if (ctrl.idleIcon) btn.image = ctrl.idleIcon;
        btn.contentTintColor = nil;
        return 1u;
    }
}

uint64_t hex_mac_status_set_visible(uint64_t handle, uint64_t visible) {
    if (!handle || ![NSThread isMainThread]) return 0;
    HexStatusCtrl *ctrl = (__bridge HexStatusCtrl *)(void *)(uintptr_t)handle;
    @autoreleasepool {
        BOOL want = (visible != 0) ? YES : NO;
        if (ctrl.item.visible != want) ctrl.item.visible = want;
        return 1u;
    }
}

uint64_t hex_mac_status_set_title(uint64_t handle, const uint8_t *title, uint64_t len) {
    if (!handle || (len > 0 && !title) || ![NSThread isMainThread]) return 0;
    HexStatusCtrl *ctrl = (__bridge HexStatusCtrl *)(void *)(uintptr_t)handle;
    @autoreleasepool {
        NSString *next = (len == 0) ? @"" : [[NSString alloc] initWithBytes:title length:(NSUInteger)len encoding:NSUTF8StringEncoding];
        if (!next) return 0;
        if ([ctrl.lastTitle isEqualToString:next]) return 1u;
        ctrl.lastTitle = next;
        NSStatusBarButton *btn = ctrl.item.button;
        if (next.length > 0) btn.font = [NSFont monospacedDigitSystemFontOfSize:13.0 weight:NSFontWeightRegular];
        btn.title = next;
        return 1u;
    }
}

static uint32_t parse_u32_tag(NSString *s) {
    const char *cs = s.UTF8String;
    if (!cs || !cs[0]) return 0u;
    long long v = strtoll(cs, NULL, 10);
    return (v > 0 && v <= UINT32_MAX) ? (uint32_t)v : 0u;
}

static NSString *status_menu_key_eq(NSString *raw) {
    if (!raw || raw.length == 0) return @"";
    if ([raw isEqualToString:@"Space"]) return @" ";
    if (raw.length >= 2 && raw.length <= 3 && [raw characterAtIndex:0] == 'F') {
        const char *cs = raw.UTF8String;
        char *end = NULL;
        long n = cs ? strtol(cs + 1, &end, 10) : 0;
        if (end && *end == '\0' && n >= 1 && n <= 20) {
            unichar ch = (unichar)(NSF1FunctionKey + (n - 1));
            return [NSString stringWithCharacters:&ch length:1];
        }
    }
    return raw;
}

// Declarative TSV menu protocol from pure Blood:
//   S                                                                -> separator
//   H\ttitle                                                         -> disabled status header
//   I\ttag\tchecked\tenabled\tkey\tmods\ttitle[\tsym[\ttint]]        -> action item (mods: ^/o/s/c, tint: ""|"red")
//   B\ttitle[\tsym[\ttint]]                                          -> begin submenu
//   E                                                                -> end submenu
//   R\tcopy_tag\tpin_tag\trow_tag\tis_rec(0|1)\tpath\ttitle\tmeta    -> recent capture custom row (272x40pt)
uint64_t hex_mac_status_set_menu(uint64_t handle, const uint8_t *spec, uint64_t len) {
    if (!handle || !spec || len == 0 || memchr(spec, 0, (size_t)len) != NULL || ![NSThread isMainThread]) return 0;
    HexStatusCtrl *ctrl = (__bridge HexStatusCtrl *)(void *)(uintptr_t)handle;
    @autoreleasepool {
        NSString *text = [[NSString alloc] initWithBytes:spec length:(NSUInteger)len encoding:NSUTF8StringEncoding];
        if (!text) return 0;
        NSMenu *root = [[NSMenu alloc] initWithTitle:hex_status_app_name()];
        root.autoenablesItems = NO;
        root.minimumWidth = kMenuMinW;
        root.delegate = ctrl;
        NSMenu *cur = root;

        for (NSString *line in [text componentsSeparatedByString:@"\n"]) {
            if (line.length == 0) continue;
            NSArray<NSString *> *cols = [line componentsSeparatedByString:@"\t"];
            NSString *kind = cols[0];
            if ([kind isEqualToString:@"S"]) {
                [cur addItem:[NSMenuItem separatorItem]];
            } else if ([kind isEqualToString:@"H"] && cols.count >= 2) {
                [cur addItem:make_item(ctrl, cols[1], 0, @"", 0, NO, NO)];
            } else if ([kind isEqualToString:@"B"] && cols.count >= 2) {
                NSMenuItem *parent = [[NSMenuItem alloc] initWithTitle:cols[1] action:nil keyEquivalent:@""];
                if (cols.count >= 3) apply_menu_symbol(parent, cols[2], cols.count >= 4 ? cols[3] : nil);
                NSMenu *sub = [[NSMenu alloc] initWithTitle:cols[1]];
                sub.autoenablesItems = NO;
                sub.minimumWidth = kSubmenuMinW;
                parent.submenu = sub;
                [cur addItem:parent];
                cur = sub;
            } else if ([kind isEqualToString:@"E"]) {
                cur = root;
            } else if ([kind isEqualToString:@"I"] && cols.count >= 7) {
                NSInteger tag = (NSInteger)strtoll(cols[1].UTF8String, NULL, 10);
                NSEventModifierFlags mods = 0;
                if ([cols[5] containsString:@"^"]) mods |= NSEventModifierFlagControl;
                if ([cols[5] containsString:@"c"]) mods |= NSEventModifierFlagCommand;
                if ([cols[5] containsString:@"o"]) mods |= NSEventModifierFlagOption;
                if ([cols[5] containsString:@"s"]) mods |= NSEventModifierFlagShift;
                NSMenuItem *mi = make_item(ctrl, cols[6], tag, status_menu_key_eq(cols[4]), mods, [cols[3] isEqualToString:@"1"], [cols[2] isEqualToString:@"1"]);
                if (cols.count >= 8) apply_menu_symbol(mi, cols[7], cols.count >= 9 ? cols[8] : nil);
                [cur addItem:mi];
            } else if ([kind isEqualToString:@"R"] && cols.count >= 8) {
                uint32_t tags[3] = { parse_u32_tag(cols[1]), parse_u32_tag(cols[2]), parse_u32_tag(cols[3]) };
                HexRecentCaptureRowView *row = [[HexRecentCaptureRowView alloc]
                    initWithCtrl:ctrl tags:tags isRecording:[cols[4] isEqualToString:@"1"] path:cols[5] title:cols[6] meta:cols[7]];
                NSMenuItem *mi = [[NSMenuItem alloc] init];
                mi.view = row;
                [cur addItem:mi];
            }
        }
        if (ctrl.menuOpen && ctrl.item.menu) {
            NSMenu *live = ctrl.item.menu;
            if (live.numberOfItems > 0 && root.numberOfItems > 0) {
                NSMenuItem *a = [live itemAtIndex:0], *b = [root itemAtIndex:0];
                if (!a.isSeparatorItem && !b.isSeparatorItem && !a.enabled && !b.enabled && a.tag == 0 && b.tag == 0) {
                    a.title = b.title;
                }
            }
            ctrl.pendingMenu = root;
        } else {
            ctrl.pendingMenu = nil;
            ctrl.item.menu = root;
        }
        return 1u;
    }
}

uint64_t hex_mac_status_poll(uint64_t handle) {
    if (!handle) return 0;
    HexStatusCtrl *ctrl = (__bridge HexStatusCtrl *)(void *)(uintptr_t)handle;
    uint32_t ri = atomic_load_explicit(&ctrl->r, memory_order_relaxed);
    uint32_t wi = atomic_load_explicit(&ctrl->w, memory_order_acquire);
    if (ri == wi) return 0;
    uint32_t cmd = ctrl->ring[ri & STATUS_RING_MASK];
    atomic_store_explicit(&ctrl->r, ri + 1u, memory_order_release);
    return (uint64_t)cmd;
}

static void hex_status_release_on_main(uint64_t handle) {
    @autoreleasepool {
        HexStatusCtrl *ctrl = (__bridge_transfer HexStatusCtrl *)(void *)(uintptr_t)handle;
        ctrl.pendingMenu = nil;
        if (ctrl.item) {
            ctrl.item.menu.delegate = nil;
            [[NSStatusBar systemStatusBar] removeStatusItem:ctrl.item];
            ctrl.item = nil;
        }
    }
}

uint64_t hex_mac_status_close(uint64_t handle) {
    if (!handle) return 0;
    if ([NSThread isMainThread]) hex_status_release_on_main(handle);
    else dispatch_async(dispatch_get_main_queue(), ^{ hex_status_release_on_main(handle); });
    return 1;
}
