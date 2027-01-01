#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import "hex_glass_kit.h"
#import "hex_host.h"
#import "thumb_stack_geom.h"
#import "thumb_stack_display.h"
#import "thumb_stack_views.h"
#import "thumb_stack_card.h"
#import "thumb_stack_flight.h"
#import <dispatch/dispatch.h>
#import <os/lock.h>
#include <math.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

// Rust Hex's card and targets (screenshot_thumbnail.rs, controls.rs, card/*.rs), with the shared glass's controls.
// ThumbCardView and ThumbHitButton live in thumb_stack_card_mac.m; action ring, delete confirmation,
// and headless test hook stay in this translation unit so state is never duplicated.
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

BOOL hex_ts_auto_close_enabled(void) {
    return atomic_load_explicit(&gThumbAutoClose, memory_order_acquire) ? YES : NO;
}
NSString *hex_ts_delete_label(void) {
    return thumbDeleteLabel();
}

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

NSView *hex_snap_thumb_card(NSImage *image, BOOL is_recording, BOOL has_audio, double duration_sec, uint64_t file_bytes, BOOL hovered, BOOL copied, BOOL dark);
NSView *hex_snap_thumb_card(NSImage *image, BOOL is_recording, BOOL has_audio, double duration_sec, uint64_t file_bytes, BOOL hovered, BOOL copied, BOOL dark) {
    ThumbCardView *v = [[ThumbCardView alloc] initWithPath:@"" kind:(is_recording ? 1u : 0u) snapshot:YES];
    v.forceDark = dark; v.hasAudio = has_audio; v.hasDuration = is_recording;
    v.durationSec = duration_sec; v.fileBytes = file_bytes; v.hovered = hovered; v.copied = copied;
    [v refreshChrome];
    if (image) {
        CGImageRef src = [image CGImageForProposedRect:NULL context:nil hints:nil];
        if (src) {
            CGImageRef cov = NULL, hov = NULL; hex_ts_render_blurred_variants(src, &cov, &hov);
            [v setSourceCGImage:src cover:cov hover:hov];
            if (cov) CGImageRelease(cov); if (hov) CGImageRelease(hov);
        }
    }
    [v setNeedsDisplay:YES];
    return v;
}
#endif
