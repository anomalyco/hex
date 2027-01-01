// Floating panel and interactive view for the macOS Screen Recording HUD.
#pragma once

#import "rec_hud_menus.h"
#import "rec_hud_views.h"
#import <AppKit/AppKit.h>

@class HexRhPanes;

// Shared state hooks implemented in rec_hud_mac.m.
void hex_rh_push_action(uint64_t act, uint64_t arg);
void hex_rh_store_rect(double x, double y, double w, double h);

// Single-TU HexRhPanes wrappers (hex_glass_panes.h is instantiated in rec_hud_mac.m
// so tests importing rec_hud_mac.m keep full HexRhPanes ivar visibility without duplicate classes).
HexRhPanes *hex_rh_panes_make(NSRect frame, BOOL dark, void (^paint)(CGContextRef ctx, int which));
void hex_rh_panes_place(HexRhPanes *panes, int i, CGRect r, CGFloat rad, NSInteger kind);
void hex_rh_panes_redraw(HexRhPanes *panes);
void hex_rh_panes_redraw_in(HexRhPanes *panes, int i, CGRect r);

// ---- Non-activating floating panel ----
@interface HexRecHudPanel : NSPanel
@property (nonatomic, assign) BOOL allowKey;
@end

// ---- Interactive HUD view (isFlipped = YES) ----
typedef enum { RH_DRAG_NONE = 0, RH_DRAG_WINDOW, RH_DRAG_SEL_NEW, RH_DRAG_SEL_MOVE, RH_DRAG_SEL_RESIZE } RhDragKind;

enum { RH_PANE_PILL = 0, RH_PANE_CARD, RH_PANE_MENU, RH_PANE_COUNT };

@interface HexRecHudView : NSView {
@public
    RhState _st;
    RhHitList _hits;
    CGRect _at[RH_PANE_COUNT];
    NSArray<NSString *> *_rows; // the open device menu
    NSInteger _rowOn;
    BOOL _forceDarkSet, _forceDark;
    BOOL _useCustomBarOrigin, _useCustomPanelOrigin, _useCustomProcPos;
    CGPoint _customBarOrigin, _customPanelOrigin, _customProcMidTop;
}
@property (nonatomic, strong) HexRhPanes *panes;
@property (nonatomic, strong) NSMutableArray<NSString *> *mics;
@property (nonatomic, strong) NSMutableArray<NSString *> *cams;
@property (nonatomic, assign) NSInteger micSelIdx, camSelIdx;
@property (nonatomic, strong) NSTrackingArea *trackArea;
@property (nonatomic, assign) RhDragKind dragKind;
@property (nonatomic, assign) int resizeDx, resizeDy;
@property (nonatomic, assign) CGPoint dragStartPt;
@property (nonatomic, assign) NSPoint dragStartScreenPt;
@property (nonatomic, assign) NSRect dragStartWinFrame;
@property (nonatomic, assign) CGRect dragStartSel;
@property (nonatomic, assign) BOOL dragMoved;
@property (nonatomic, copy) void (^onDiscardConfirmChanged)(BOOL armed);
@property (nonatomic, copy) void (^onLiveDragged)(NSPoint newOrigin);
@property (nonatomic, copy) void (^onLayoutChanged)(void);

- (NSArray<NSString *> *)menuLabelsFor:(int)menuKind checked:(NSInteger *)outChecked;
- (void)plan;
- (void)tick:(double)dt;
@end
