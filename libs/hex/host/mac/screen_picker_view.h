// Overlay panel, interactive reticle view, and shared controller interface for
// the macOS screen picker. Implemented in screen_picker_view_mac.m and
// screen_picker_mac.m.
#pragma once

#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <QuartzCore/QuartzCore.h>
#include <stdint.h>

@class HexFrozenImage;
@class HexPickerBar;
@class HexPickerController;
@class HexPickerOptionsMenu;
@class HexPickerView;

static inline double hex_sp_main_height(void) {
    return (double)CGDisplayBounds(CGMainDisplayID()).size.height;
}
static inline CGRect hex_sp_cg_rect(NSRect r) {
    double h = hex_sp_main_height();
    return CGRectMake(r.origin.x, h - (r.origin.y + r.size.height), r.size.width, r.size.height);
}
static inline uint64_t hex_sp_display_id(NSScreen *s) {
    NSNumber *n = s.deviceDescription[@"NSScreenNumber"];
    return n ? (uint64_t)n.unsignedIntValue : (uint64_t)CGMainDisplayID();
}

// Read-only bridges into screen_picker_options.h state (owned solely by screen_picker_mac.m).
uint64_t hex_sp_shot_timer(void);
BOOL hex_sp_cursor_info(void);

@interface HexPickerPanel : NSPanel
@property (nonatomic, copy) void (^onEscape)(void);
@property (nonatomic, copy) void (^onSpace)(void);
@property (nonatomic, copy) void (^onFlags)(NSEventModifierFlags);
@property (nonatomic, copy) void (^onDismiss)(void);
@end

@interface HexPickerController : NSObject {
@public
    uint64_t openSeq, mode, hoverTarget;
    BOOL recMic, recSys, recWindow, hasHover, completed, showLoupe, hideToolbar;
    id flagsGlobalMon, clickGlobalMon, appHideObs, sessionResignObs;
    NSMutableArray<id> *closeObservers;
    CGRect hoverRectCG; NSString *hoverTitle;
    NSMutableArray<HexPickerPanel *> *panels; NSMutableArray<HexPickerView *> *views;
    NSArray<NSDictionary *> *windowList; HexPickerBar *bar;
    HexPickerOptionsMenu *optsMenu;
    NSView *toolbar; // the bar's glass, whose frame says where the pointer is an arrow
    NSDictionary<NSNumber *, HexFrozenImage *> *frozenFrames;
    __weak HexPickerView *toolbarHost;
}
- (instancetype)initWithMode:(uint64_t)m mic:(BOOL)mic sys:(BOOL)sys frozen:(NSDictionary<NSNumber *, HexFrozenImage *> *)frozen;
- (BOOL)present;
- (void)teardown;
- (void)cancel;
- (void)handleSpace;
- (void)updateLoupeFromFlags:(NSEventModifierFlags)flags;
- (void)attachFrozen:(NSDictionary<NSNumber *, HexFrozenImage *> *)frozen hideIcons:(BOOL)hideIcons;
- (void)confirmFullscreenRecord;
- (void)confirmWithMode:(uint64_t)m target:(uint64_t)t rectCG:(CGRect)r;
- (void)mouseMovedAtAppKitPoint:(NSPoint)pt;
@end

@interface HexPickerView : NSView {
@public
    __weak HexPickerController *ctrl; NSScreen *screen; NSTrackingArea *trackingArea;
    BOOL hasSelection, dragging, hasCursor, overToolbar;
    NSRect selectionRect; NSPoint dragStart, cursorPt;
    CGImageRef frozenImage; CGRect frozenBoundsCG;
    CALayer *frozenLayer;
}
- (instancetype)initWithFrame:(NSRect)f screen:(NSScreen *)s controller:(HexPickerController *)c;
- (NSRect)localRectForCG:(CGRect)cg;
@end
