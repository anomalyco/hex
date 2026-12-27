#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import "hex_glass_kit.h"
#import "hex_host.h"
#import <dispatch/dispatch.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static const CGFloat kPinRadius = 12.0, kPinBtn = 26.0, kPinMinW = 120.0, kPinMinH = 80.0;
static const CGFloat kPinMinScale = 0.25, kPinMaxScale = 4.0, kPinMaxScreenFrac = 0.65, kPinStagger = 24.0;
static const NSUInteger kPinMaxOpen = 12;
static const size_t kPinMaxBytes = 256u * 1024u * 1024u;
static const uint64_t kPinPathCap = 4096u;
static atomic_uint_fast64_t gPinSeq = 0, gPinCloseGen = 0;

static BOOL pinLooksLikeImage(const uint8_t *b, size_t n) {
    if (n < 4) return NO;
    if (n >= 8 && memcmp(b, "\x89PNG\r\n\x1a\n", 8) == 0) return YES;
    if (b[0] == 0xff && b[1] == 0xd8 && b[2] == 0xff) return YES;
    if (memcmp(b, "GIF8", 4) == 0 || memcmp(b, "II*\0", 4) == 0 || memcmp(b, "MM\0*", 4) == 0) return YES;
    if (n >= 12 && (memcmp(b, "RIFF", 4) == 0 && memcmp(b + 8, "WEBP", 4) == 0)) return YES;
    return (n >= 12 && memcmp(b + 4, "ftyp", 4) == 0) || (b[0] == 'B' && b[1] == 'M');
}

static dispatch_queue_t pinDecodeQueue(void) {
    static dispatch_queue_t q; static dispatch_once_t o;
    dispatch_once(&o, ^{
        dispatch_queue_attr_t a = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_CONCURRENT, QOS_CLASS_USER_INITIATED, 0);
        q = dispatch_queue_create("com.bloodhex.pin.decode", a);
    });
    return q;
}

static NSData *pinReadAllFd(int fd, size_t hint) {
    if (hint == 0 || hint > kPinMaxBytes) return nil;
    uint8_t *buf = (uint8_t *)malloc(hint); if (!buf) return nil;
    size_t off = 0;
    while (off < hint) {
        ssize_t nr = read(fd, buf + off, hint - off);
        if (nr > 0) off += (size_t)nr;
        else if (nr == 0) break;
        else if (errno != EINTR) { free(buf); return nil; }
    }
    if (off == 0) { free(buf); return nil; }
    return [NSData dataWithBytesNoCopy:buf length:off freeWhenDone:YES];
}

@interface HexPinPanel : NSPanel
@end
@implementation HexPinPanel
- (BOOL)canBecomeKeyWindow { return YES; }
@end

@interface HexPinButton : NSButton
@property (nonatomic, copy) NSString *symbol;
@property (nonatomic, assign) BOOL over;
@end
@implementation HexPinButton
- (BOOL)isFlipped { return NO; }
- (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }
- (void)mouseEntered:(NSEvent *)e { (void)e; self.over = YES; self.needsDisplay = YES; }
- (void)mouseExited:(NSEvent *)e { (void)e; self.over = NO; self.needsDisplay = YES; }
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    NSRect b = self.bounds;
    hg_draw_puck(NSGraphicsContext.currentContext.CGContext, CGPointMake(NSMidX(b), NSMidY(b)), kPinBtn, self.symbol, 11.0, NSFontWeightSemibold,
                 (HgTouch){ self.over, self.isHighlighted, 0.0 }, NO);
}
@end

@interface HexPinView : NSView
@property (nonatomic, strong) NSImage *image;
@property (nonatomic, assign) BOOL hovered, dragging;
@property (nonatomic, assign) NSPoint dragStartScreen, dragStartOrigin;
@property (nonatomic, strong, nullable) NSTrackingArea *trackingArea;
@property (nonatomic, strong) HexPinButton *btnClose, *btnCopy, *btnReset;
@property (nonatomic, copy, nullable) void (^onClose)(void), (^onCloseAll)(void), (^onResetSize)(void), (^onCopy)(void), (^onReveal)(void);
@property (nonatomic, copy, nullable) void (^onScaleBy)(CGFloat factor);
- (instancetype)initWithFrame:(NSRect)frame image:(NSImage *)img;
@end

@implementation HexPinView
- (BOOL)isFlipped { return YES; }

- (HexPinButton *)makeBtn:(NSString *)sym label:(NSString *)label action:(SEL)sel {
    HexPinButton *b = [[HexPinButton alloc] initWithFrame:NSMakeRect(0, 0, kPinBtn, kPinBtn)];
    b.symbol = sym; b.bordered = NO; b.title = @""; b.toolTip = label; [b setAccessibilityLabel:label];
    [b setButtonType:NSButtonTypeMomentaryChange]; b.focusRingType = NSFocusRingTypeNone; b.wantsLayer = YES;
    [b addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect owner:b userInfo:nil]];
    b.target = self; b.action = sel; b.hidden = YES;
    [self addSubview:b];
    return b;
}

- (instancetype)initWithFrame:(NSRect)frame image:(NSImage *)img {
    if ((self = [super initWithFrame:frame])) {
        _image = img; self.wantsLayer = YES;
        self.layer.cornerRadius = kPinRadius; self.layer.cornerCurve = kCACornerCurveContinuous;
        self.layer.masksToBounds = YES; self.layer.borderWidth = 0.5;
        self.btnClose = [self makeBtn:@"xmark" label:@"Close" action:@selector(actClose:)];
        self.btnCopy = [self makeBtn:@"doc.on.doc" label:@"Copy Image" action:@selector(actCopy:)];
        self.btnReset = [self makeBtn:@"1.magnifyingglass|arrow.up.left.and.arrow.down.right" label:@"Reset Size" action:@selector(actReset:)];
        [self refreshChrome]; [self layout];
    }
    return self;
}

- (void)refreshChrome {
    BOOL dark = [[self.effectiveAppearance bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]] isEqualToString:NSAppearanceNameDarkAqua];
    self.layer.borderColor = (dark ? hg_white(0.24) : hg_black(0.14)).CGColor;
    self.layer.backgroundColor = hg_rgba(dark ? HG_SMOKE : HG_PAPER, 1.0).CGColor;
}

- (void)viewDidChangeEffectiveAppearance { [super viewDidChangeEffectiveAppearance]; [self refreshChrome]; }

- (void)layout {
    [super layout];
    CGFloat w = NSWidth(self.bounds);
    CGFloat in = 8.0;
    self.btnClose.frame = NSMakeRect(in, in, kPinBtn, kPinBtn);
    self.btnReset.frame = NSMakeRect(w - in - kPinBtn, in, kPinBtn, kPinBtn);
    self.btnCopy.frame = NSMakeRect(w - in - 2.0 * kPinBtn - 6.0, in, kPinBtn, kPinBtn);
    BOOL wide = (w >= 116.0);
    self.btnClose.hidden = !self.hovered; self.btnCopy.hidden = !self.hovered || !wide; self.btnReset.hidden = !self.hovered || !wide;
}

- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    NSSize is = self.image.size; CGFloat w = NSWidth(self.bounds), h = NSHeight(self.bounds);
    if (is.width <= 0.0 || is.height <= 0.0 || w <= 0.0 || h <= 0.0) return;
    CGFloat sc = MIN(w / is.width, h / is.height), fw = is.width * sc, fh = is.height * sc;
    NSRect dst = NSMakeRect((w - fw) * 0.5, (h - fh) * 0.5, fw, fh);
    [NSGraphicsContext currentContext].imageInterpolation = NSImageInterpolationHigh;
    [self.image drawInRect:dst fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1.0 respectFlipped:YES hints:nil];
}

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (self.trackingArea) [self removeTrackingArea:self.trackingArea];
    NSTrackingAreaOptions o = NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect;
    self.trackingArea = [[NSTrackingArea alloc] initWithRect:self.bounds options:o owner:self userInfo:nil];
    [self addTrackingArea:self.trackingArea];
}

- (void)mouseEntered:(NSEvent *)e { (void)e; self.hovered = YES; hg_fade(self, 0.14); [self setNeedsLayout:YES]; }
- (void)mouseExited:(NSEvent *)e { (void)e; self.hovered = NO; hg_fade(self, 0.18); [self setNeedsLayout:YES]; }
- (BOOL)acceptsFirstMouse:(NSEvent *)e { (void)e; return YES; }
- (BOOL)acceptsFirstResponder { return YES; }

- (void)mouseDown:(NSEvent *)e {
    [self.window makeKeyAndOrderFront:nil];
    if (e.clickCount == 2) { if (self.onClose) self.onClose(); return; }
    self.dragging = YES; self.dragStartScreen = [NSEvent mouseLocation]; self.dragStartOrigin = self.window.frame.origin;
}

- (void)mouseDragged:(NSEvent *)e {
    (void)e; if (!self.dragging || !self.window) return;
    NSPoint cur = [NSEvent mouseLocation];
    [self.window setFrameOrigin:NSMakePoint(self.dragStartOrigin.x + cur.x - self.dragStartScreen.x,
                                            self.dragStartOrigin.y + cur.y - self.dragStartScreen.y)];
}

- (void)mouseUp:(NSEvent *)e { (void)e; self.dragging = NO; }

- (void)scrollWheel:(NSEvent *)e {
    CGFloat dy = e.scrollingDeltaY; if (fabs(dy) < 0.01) return;
    CGFloat f = exp(e.hasPreciseScrollingDeltas ? dy * 0.004 : dy * 0.08);
    if (self.onScaleBy) self.onScaleBy(f);
}

- (void)magnifyWithEvent:(NSEvent *)e {
    CGFloat f = 1.0 + e.magnification;
    if (f > 0.1 && self.onScaleBy) self.onScaleBy(f);
}

- (void)cancelOperation:(id)s { (void)s; if (self.onClose) self.onClose(); }

- (void)keyDown:(NSEvent *)e {
    if (e.keyCode == 53) { if (self.onClose) self.onClose(); return; }
    NSString *ch = e.charactersIgnoringModifiers;
    if ([ch isEqualToString:@"+"] || [ch isEqualToString:@"="]) { if (self.onScaleBy) self.onScaleBy(1.1); return; }
    if ([ch isEqualToString:@"-"]) { if (self.onScaleBy) self.onScaleBy(1.0 / 1.1); return; }
    if ([ch isEqualToString:@"0"]) { if (self.onResetSize) self.onResetSize(); return; }
    [super keyDown:e];
}

- (BOOL)performKeyEquivalent:(NSEvent *)e {
    NSEventModifierFlags mods = e.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
    NSString *ch = e.charactersIgnoringModifiers.lowercaseString;
    if (mods == NSEventModifierFlagCommand && [ch isEqualToString:@"w"]) { if (self.onClose) self.onClose(); return YES; }
    if (mods == NSEventModifierFlagCommand && [ch isEqualToString:@"c"]) { if (self.onCopy) self.onCopy(); return YES; }
    return [super performKeyEquivalent:e];
}

- (NSMenu *)menuForEvent:(NSEvent *)e {
    (void)e; NSMenu *m = [[NSMenu alloc] initWithTitle:@""];
    [[m addItemWithTitle:@"Copy Image" action:@selector(actCopy:) keyEquivalent:@""] setTarget:self];
    [[m addItemWithTitle:@"Reset Size" action:@selector(actReset:) keyEquivalent:@""] setTarget:self];
    [[m addItemWithTitle:@"Reveal in Finder" action:@selector(actReveal:) keyEquivalent:@""] setTarget:self];
    [m addItem:[NSMenuItem separatorItem]];
    [[m addItemWithTitle:@"Close" action:@selector(actClose:) keyEquivalent:@""] setTarget:self];
    [[m addItemWithTitle:@"Close All Pins" action:@selector(actCloseAll:) keyEquivalent:@""] setTarget:self];
    return m;
}

- (void)actClose:(id)s { (void)s; if (self.onClose) self.onClose(); }
- (void)actCloseAll:(id)s { (void)s; if (self.onCloseAll) self.onCloseAll(); }
- (void)actReset:(id)s { (void)s; if (self.onResetSize) self.onResetSize(); }
- (void)actCopy:(id)s { (void)s; if (self.onCopy) self.onCopy(); }
- (void)actReveal:(id)s { (void)s; if (self.onReveal) self.onReveal(); }
@end

@interface HexPinController : NSObject
@property (nonatomic, strong, nullable) HexPinPanel *panel;
@property (nonatomic, strong, nullable) HexPinView *view;
@property (nonatomic, copy) NSString *filePath;
@property (nonatomic, strong) NSImage *image;
@property (nonatomic, assign) NSSize baseSize;
@property (nonatomic, assign) CGFloat scaleFactor;
- (instancetype)initWithImage:(NSImage *)img pxSize:(NSSize)px path:(NSString *)path index:(NSUInteger)index;
- (void)closePin;
@end

static NSMutableArray<HexPinController *> *pinStore(void) {
    static NSMutableArray<HexPinController *> *a; static dispatch_once_t o;
    dispatch_once(&o, ^{ a = [NSMutableArray array]; });
    return a;
}

static void pinCloseAllMain(void) {
    for (HexPinController *c in [pinStore() copy]) [c closePin];
}

@implementation HexPinController
- (instancetype)initWithImage:(NSImage *)img pxSize:(NSSize)px path:(NSString *)path index:(NSUInteger)index {
    if ((self = [super init])) {
        _filePath = [path copy]; _image = img; _scaleFactor = 1.0;
        NSScreen *scr = [NSScreen mainScreen] ?: NSScreen.screens.firstObject;
        NSRect vf = scr ? scr.visibleFrame : NSMakeRect(0, 0, 1280, 800);
        CGFloat backing = (scr && scr.backingScaleFactor > 0.0) ? scr.backingScaleFactor : 2.0;
        CGFloat ptW = MAX(1.0, px.width / backing), ptH = MAX(1.0, px.height / backing);
        CGFloat maxW = MAX(kPinMinW, NSWidth(vf) * kPinMaxScreenFrac), maxH = MAX(kPinMinH, NSHeight(vf) * kPinMaxScreenFrac);
        CGFloat fit = MIN(1.0, MIN(maxW / ptW, maxH / ptH));
        CGFloat w = ptW * fit, h = ptH * fit;
        if (w < kPinMinW || h < kPinMinH) {
            CGFloat applied = MIN(MAX(kPinMinW / w, kPinMinH / h), MAX(1.0, MIN(maxW / ptW, maxH / ptH) / MAX(fit, 1e-6)));
            w = MIN(maxW, MAX(kPinMinW, w * applied)); h = MIN(maxH, MAX(kPinMinH, h * applied));
        }
        _baseSize = NSMakeSize(round(w), round(h));
        CGFloat stag = (CGFloat)(index % 6) * kPinStagger;
        CGFloat x = MAX(NSMinX(vf), MIN(NSMinX(vf) + (NSWidth(vf) - _baseSize.width) * 0.5 + stag, NSMaxX(vf) - _baseSize.width));
        CGFloat y = MAX(NSMinY(vf), MIN(NSMinY(vf) + (NSHeight(vf) - _baseSize.height) * 0.5 - stag, NSMaxY(vf) - _baseSize.height));
        NSRect frame = NSMakeRect(round(x), round(y), _baseSize.width, _baseSize.height);
        HexPinPanel *p = [[HexPinPanel alloc] initWithContentRect:frame styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                                                          backing:NSBackingStoreBuffered defer:NO];
        p.level = NSFloatingWindowLevel; p.sharingType = NSWindowSharingNone;
        p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorStationary;
        p.opaque = NO; p.backgroundColor = [NSColor clearColor]; p.hasShadow = YES;
        p.hidesOnDeactivate = NO; p.releasedWhenClosed = NO; p.acceptsMouseMovedEvents = YES;
        HexPinView *v = [[HexPinView alloc] initWithFrame:NSMakeRect(0, 0, frame.size.width, frame.size.height) image:img];
        v.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        __weak HexPinController *ws = self;
        v.onClose = ^{ [ws closePin]; }; v.onCloseAll = ^{ pinCloseAllMain(); };
        v.onScaleBy = ^(CGFloat f) { [ws applyScaleFactor:(ws.scaleFactor * f)]; };
        v.onResetSize = ^{ [ws applyScaleFactor:1.0]; };
        v.onCopy = ^{ [ws copyImage]; }; v.onReveal = ^{ [ws revealFile]; };
        p.contentView = v; _panel = p; _view = v;
        p.alphaValue = hg_reduce_motion() ? 1.0 : 0.0;
        [p orderFrontRegardless];
        hg_enter(v, 0.94, 0.0);
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) { ctx.duration = 0.16; p.animator.alphaValue = 1.0; }];
    }
    return self;
}

- (void)applyScaleFactor:(CGFloat)target {
    if (!self.panel) return;
    CGFloat minF = MAX(kPinMinScale, MAX(64.0 / MAX(1.0, self.baseSize.width), 48.0 / MAX(1.0, self.baseSize.height)));
    CGFloat clamped = MAX(MIN(minF, kPinMaxScale), MIN(kPinMaxScale, target));
    NSSize next = NSMakeSize(round(self.baseSize.width * clamped), round(self.baseSize.height * clamped));
    self.scaleFactor = clamped;
    NSRect cur = self.panel.frame;
    [self.panel setFrame:NSMakeRect(round(NSMidX(cur) - next.width * 0.5), round(NSMidY(cur) - next.height * 0.5), next.width, next.height) display:YES];
}

- (void)copyImage {
    const char *u = self.filePath.UTF8String; NSUInteger n = [self.filePath lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
    if (u && n > 0 && hex_mac_pb_write_file((const uint8_t *)u, (uint64_t)n) != 0) return;
    if (!self.image) return;
    NSPasteboard *pb = [NSPasteboard generalPasteboard];
    [pb clearContents]; [pb writeObjects:@[self.image]];
}

- (void)revealFile {
    const char *u = self.filePath.UTF8String; NSUInteger n = [self.filePath lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
    if (u && n > 0) (void)hex_mac_reveal_path((const uint8_t *)u, (uint64_t)n, 1u);
}

- (void)closePin {
    [pinStore() removeObjectIdenticalTo:self];
    HexPinView *v = self.view; self.view = nil;
    v.onClose = nil; v.onCloseAll = nil; v.onScaleBy = nil; v.onResetSize = nil; v.onCopy = nil; v.onReveal = nil;
    HexPinPanel *p = self.panel; self.panel = nil;
    if (!p.isVisible || hg_reduce_motion()) { [p orderOut:nil]; [p close]; return; }
    p.ignoresMouseEvents = YES;
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) { ctx.duration = 0.12; p.animator.alphaValue = 0.0; }
                        completionHandler:^{ [p orderOut:nil]; [p close]; }];
}
@end

uint64_t hex_mac_pin_open(const uint8_t *path, uint64_t path_len) {
    if (!NSApp || !path || path_len == 0 || path_len > kPinPathCap || memchr(path, 0, (size_t)path_len) != NULL) return 0;
    @autoreleasepool {
        NSString *p = [[NSString alloc] initWithBytes:path length:(NSUInteger)path_len encoding:NSUTF8StringEncoding];
        const char *fs = p.length > 0 ? p.fileSystemRepresentation : NULL;
        if (!fs || !fs[0]) return 0;
        int fd = open(fs, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK); if (fd < 0) return 0;
        struct stat st; uint8_t hdr[16];
        if (fstat(fd, &st) != 0 || !S_ISREG(st.st_mode) || st.st_size <= 0 || (uint64_t)st.st_size > kPinMaxBytes) { close(fd); return 0; }
        ssize_t hn = pread(fd, hdr, sizeof(hdr), 0);
        if (hn < 4 || !pinLooksLikeImage(hdr, (size_t)hn)) { close(fd); return 0; }
        size_t fsize = (size_t)st.st_size;
        uint64_t gen = atomic_fetch_add_explicit(&gPinSeq, 1u, memory_order_acq_rel) + 1u;
        dispatch_async(pinDecodeQueue(), ^{ @autoreleasepool {
            NSData *data = pinReadAllFd(fd, fsize); close(fd);
            if (!data || gen <= atomic_load_explicit(&gPinCloseGen, memory_order_acquire)) return;
            NSImage *img = [[NSImage alloc] initWithData:data];
            NSImageRep *rep = img.representations.firstObject;
            NSSize px = (rep && rep.pixelsWide > 0 && rep.pixelsHigh > 0) ? NSMakeSize((CGFloat)rep.pixelsWide, (CGFloat)rep.pixelsHigh) : img.size;
            if (!img || px.width <= 0.0 || px.height <= 0.0) return;
            dispatch_async(dispatch_get_main_queue(), ^{
                if (!NSApp || gen <= atomic_load_explicit(&gPinCloseGen, memory_order_acquire)) return;
                NSMutableArray<HexPinController *> *store = pinStore();
                while (store.count >= kPinMaxOpen) [store.firstObject closePin];
                HexPinController *ctrl = [[HexPinController alloc] initWithImage:img pxSize:px path:p index:store.count];
                if (ctrl) [store addObject:ctrl];
            });
        } });
        return 1u;
    }
}

uint64_t hex_mac_pin_close_all(void) {
    uint64_t gen = atomic_fetch_add_explicit(&gPinSeq, 1u, memory_order_acq_rel) + 1u;
    atomic_store_explicit(&gPinCloseGen, gen, memory_order_release);
    if (!NSApp) return 1u;
    if ([NSThread isMainThread]) pinCloseAllMain(); else dispatch_async(dispatch_get_main_queue(), ^{ pinCloseAllMain(); });
    return 1u;
}