// In-bar picker options state, per-shot timer override, and native Options menu
// (Hex #4051 / #4082). Included only by screen_picker_mac.m (and its unit test).
#ifndef HEX_SCREEN_PICKER_OPTIONS_H
#define HEX_SCREEN_PICKER_OPTIONS_H

#import "hex_host.h"
#import "screen_picker_geom.h"
#import <AppKit/AppKit.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>

#define HEX_PO_FLAG_CURSOR_INFO 1ull
#define HEX_PO_FLAG_HIDE_ICONS 2ull
#define HEX_PO_DIRTY_CURSOR_INFO 1ull
#define HEX_PO_DIRTY_HIDE_ICONS 2ull
#define HEX_PO_DIRTY_POSITION 4ull

typedef struct {
    uint64_t default_timer; // configured delay offered by the opt-in toolbar toggle (0 hides it)
    uint64_t shot_timer;    // armed delay for the current session only (always starts 0)
    uint64_t flags;
    uint64_t pos_kind;
    double pos_x;
    double pos_y;
} HexPickerOptsSnapshot;

static pthread_mutex_t g_po_mu = PTHREAD_MUTEX_INITIALIZER;
static HexPickerOptsSnapshot g_po = { 0, 0, 0, HEX_PICKER_POS_TOP, 0.5, 0.5 };
static uint64_t g_po_dirty = 0;
static uint64_t g_po_committed_timer_word = 0;
static atomic_bool g_po_menu_open = false;

static inline BOOL hex_po_menu_open(void) {
    return atomic_load_explicit(&g_po_menu_open, memory_order_acquire) ? YES : NO;
}

static inline HexPickerOptsSnapshot hex_po_snapshot(void) {
    pthread_mutex_lock(&g_po_mu);
    HexPickerOptsSnapshot s = g_po;
    pthread_mutex_unlock(&g_po_mu);
    return s;
}

static inline BOOL hex_po_cursor_info(void) {
    return (hex_po_snapshot().flags & HEX_PO_FLAG_CURSOR_INFO) != 0;
}

static inline BOOL hex_po_hide_desktop_icons(void) {
    return (hex_po_snapshot().flags & HEX_PO_FLAG_HIDE_ICONS) != 0;
}

static inline void hex_po_set_shot_timer(uint64_t seconds) {
    pthread_mutex_lock(&g_po_mu);
    g_po.shot_timer = (uint64_t)hex_picker_normalize_timer(seconds);
    pthread_mutex_unlock(&g_po_mu);
}

static inline uint64_t hex_po_commit_shot_timer(void) {
    pthread_mutex_lock(&g_po_mu);
    uint64_t sec = g_po.shot_timer;
    g_po_committed_timer_word = 1ull | (sec << 1u);
    pthread_mutex_unlock(&g_po_mu);
    return sec;
}

static inline uint64_t hex_po_toggle_default_timer(void) {
    pthread_mutex_lock(&g_po_mu);
    g_po.shot_timer = (g_po.shot_timer > 0) ? 0 : g_po.default_timer;
    uint64_t next = g_po.shot_timer;
    pthread_mutex_unlock(&g_po_mu);
    return next;
}

static inline void hex_po_reset_session_timer(void) {
    pthread_mutex_lock(&g_po_mu);
    g_po.shot_timer = 0;
    g_po_committed_timer_word = 0;
    pthread_mutex_unlock(&g_po_mu);
}

static inline uint64_t hex_po_take_shot_timer(void) {
    pthread_mutex_lock(&g_po_mu);
    uint64_t w = g_po_committed_timer_word;
    g_po_committed_timer_word = 0;
    pthread_mutex_unlock(&g_po_mu);
    return w;
}

static inline void hex_po_toggle_flag(uint64_t flag, uint64_t dirty_bit) {
    pthread_mutex_lock(&g_po_mu);
    g_po.flags ^= flag;
    g_po_dirty |= dirty_bit;
    pthread_mutex_unlock(&g_po_mu);
    hex_mac_wake_ui();
}

static inline void hex_po_record_position(uint64_t kind, double nx, double ny) {
    uint64_t k = kind <= HEX_PICKER_POS_CUSTOM ? kind : HEX_PICKER_POS_TOP;
    double cx = isfinite(nx) ? hex_pg_clamp(nx, 0.0, 1.0) : 0.5;
    double cy = isfinite(ny) ? hex_pg_clamp(ny, 0.0, 1.0) : 0.5;
    pthread_mutex_lock(&g_po_mu);
    g_po.pos_kind = k;
    g_po.pos_x = cx;
    g_po.pos_y = cy;
    g_po_dirty |= HEX_PO_DIRTY_POSITION;
    pthread_mutex_unlock(&g_po_mu);
    hex_mac_wake_ui();
}

uint64_t hex_mac_picker_set_options(uint64_t timer_seconds, uint64_t flags,
                                    uint64_t pos_kind, double pos_x, double pos_y) {
    pthread_mutex_lock(&g_po_mu);
    // Match Hex 3: timer_seconds configures the opt-in toggle; every new session starts unarmed.
    g_po.default_timer = (uint64_t)hex_picker_normalize_timer(timer_seconds);
    g_po.shot_timer = 0;
    g_po.flags = flags & (HEX_PO_FLAG_CURSOR_INFO | HEX_PO_FLAG_HIDE_ICONS);
    g_po.pos_kind = pos_kind <= HEX_PICKER_POS_CUSTOM ? pos_kind : HEX_PICKER_POS_TOP;
    g_po.pos_x = isfinite(pos_x) ? hex_pg_clamp(pos_x, 0.0, 1.0) : 0.5;
    g_po.pos_y = isfinite(pos_y) ? hex_pg_clamp(pos_y, 0.0, 1.0) : 0.5;
    g_po_dirty = 0;
    g_po_committed_timer_word = 0;
    pthread_mutex_unlock(&g_po_mu);
    return 1u;
}

uint64_t hex_mac_picker_poll_options(uint64_t *out_words, uint64_t words_cap,
                                     double *out_pos, uint64_t pos_cap) {
    pthread_mutex_lock(&g_po_mu);
    uint64_t dirty = g_po_dirty;
    if (dirty == 0) {
        pthread_mutex_unlock(&g_po_mu);
        return 0;
    }
    if (out_words && words_cap >= 1) out_words[0] = g_po.flags;
    if (out_words && words_cap >= 2) out_words[1] = g_po.pos_kind;
    if (out_pos && pos_cap >= 1) out_pos[0] = g_po.pos_x;
    if (out_pos && pos_cap >= 2) out_pos[1] = g_po.pos_y;
    g_po_dirty = 0;
    pthread_mutex_unlock(&g_po_mu);
    return dirty;
}

@interface HexPickerOptionsMenu : NSObject
@property (nonatomic, copy) void (^onChange)(BOOL discardFrozen);
- (void)popupFromButton:(NSView *)anchor;
@end

@implementation HexPickerOptionsMenu
- (void)onTimer:(NSMenuItem *)item {
    uint64_t sec = (uint64_t)item.tag;
    hex_po_set_shot_timer(sec);
    if (self.onChange) self.onChange(sec > 0);
}
- (void)onCursorInfo:(NSMenuItem *)item {
    (void)item;
    hex_po_toggle_flag(HEX_PO_FLAG_CURSOR_INFO, HEX_PO_DIRTY_CURSOR_INFO);
    if (self.onChange) self.onChange(NO);
}
- (void)onHideIcons:(NSMenuItem *)item {
    (void)item;
    hex_po_toggle_flag(HEX_PO_FLAG_HIDE_ICONS, HEX_PO_DIRTY_HIDE_ICONS);
    if (self.onChange) self.onChange(YES);
}
- (void)onPosition:(NSMenuItem *)item {
    hex_po_record_position((uint64_t)item.tag, 0.5, 0.5);
    if (self.onChange) self.onChange(NO);
}
- (NSMenu *)buildMenu {
    HexPickerOptsSnapshot s = hex_po_snapshot();
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"Options"];
    menu.autoenablesItems = NO;
    menu.appearance = [NSAppearance appearanceNamed:NSAppearanceNameVibrantDark];

    NSMenuItem *hdr = [[NSMenuItem alloc] initWithTitle:@"Timer (this shot)" action:nil keyEquivalent:@""];
    hdr.enabled = NO;
    [menu addItem:hdr];
    static const uint64_t timers[5] = { 0, 2, 3, 5, 10 };
    NSArray<NSString *> *labels = @[ @"Off", @"2 seconds", @"3 seconds", @"5 seconds", @"10 seconds" ];
    for (NSUInteger i = 0; i < 5; i++) {
        NSMenuItem *it = [[NSMenuItem alloc] initWithTitle:labels[i] action:@selector(onTimer:) keyEquivalent:@""];
        it.target = self;
        it.tag = (NSInteger)timers[i];
        it.state = (s.shot_timer == timers[i]) ? NSControlStateValueOn : NSControlStateValueOff;
        [menu addItem:it];
    }

    [menu addItem:[NSMenuItem separatorItem]];
    NSMenuItem *ci = [[NSMenuItem alloc] initWithTitle:@"Show cursor coordinates and selection size" action:@selector(onCursorInfo:) keyEquivalent:@""];
    ci.target = self;
    ci.state = (s.flags & HEX_PO_FLAG_CURSOR_INFO) ? NSControlStateValueOn : NSControlStateValueOff;
    [menu addItem:ci];

    NSMenuItem *hi = [[NSMenuItem alloc] initWithTitle:@"Hide desktop icons" action:@selector(onHideIcons:) keyEquivalent:@""];
    hi.target = self;
    hi.state = (s.flags & HEX_PO_FLAG_HIDE_ICONS) ? NSControlStateValueOn : NSControlStateValueOff;
    [menu addItem:hi];

    [menu addItem:[NSMenuItem separatorItem]];
    NSMenuItem *ph = [[NSMenuItem alloc] initWithTitle:@"Toolbar position" action:nil keyEquivalent:@""];
    ph.enabled = NO;
    [menu addItem:ph];
    NSArray<NSString *> *posNames = @[ @"Top", @"Bottom", @"Center" ];
    for (NSUInteger i = 0; i < 3; i++) {
        NSMenuItem *it = [[NSMenuItem alloc] initWithTitle:posNames[i] action:@selector(onPosition:) keyEquivalent:@""];
        it.target = self;
        it.tag = (NSInteger)i;
        it.state = (s.pos_kind == i) ? NSControlStateValueOn : NSControlStateValueOff;
        [menu addItem:it];
    }
    return menu;
}
- (void)popupFromButton:(NSView *)anchor {
    if (!anchor || !anchor.window) return;
    NSMenu *menu = [self buildMenu];
    [[NSCursor arrowCursor] set];
    atomic_store_explicit(&g_po_menu_open, true, memory_order_release);
    NSPoint pt = NSMakePoint(0.0, -6.0);
    [menu popUpMenuPositioningItem:nil atLocation:pt inView:anchor];
    atomic_store_explicit(&g_po_menu_open, false, memory_order_release);
}
@end

#endif // HEX_SCREEN_PICKER_OPTIONS_H
