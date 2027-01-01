#pragma once

#import <AppKit/AppKit.h>
#include <stdint.h>

@class ThumbHitButton;

NS_ASSUME_NONNULL_BEGIN

// Shared state accessors backed by thumb_stack_mac.m's single-TU atomics.
BOOL hex_ts_auto_close_enabled(void);
NSString *hex_ts_delete_label(void);

// Renders blurred cover/hover variants using the card module's shared CIContext.
void hex_ts_render_blurred_variants(CGImageRef _Nullable src,
                                    CGImageRef _Nullable * _Nonnull outCover,
                                    CGImageRef _Nullable * _Nonnull outHover);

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
- (void)setSourceCGImage:(nullable CGImageRef)img cover:(nullable CGImageRef)cover hover:(nullable CGImageRef)hover;
- (BOOL)isDark;
- (void)refreshChrome;
- (void)syncButtons;
- (void)updateIdleTimer;
- (void)cancelSwipeAnimated:(BOOL)animated;
- (void)stop;
- (BOOL)hasFocus;
- (NSMenu *)buildMenuFull:(BOOL)full;
- (void)pinClicked:(nullable id)s;
- (void)playClicked:(nullable id)s;
- (void)trashClicked:(nullable id)s;
- (void)dismissClicked:(nullable id)s;
- (void)triggerManualDismiss;
@end

NS_ASSUME_NONNULL_END
