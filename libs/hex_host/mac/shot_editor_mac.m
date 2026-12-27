// Native macOS Screenshot Editor v11 (#4176, #4267, #4278).
// C-ABI: hex_mac_shot_editor_{open,is_open,close}, hex_mac_system_is_dark.
#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import "hex_host.h"
#import "shot_editor_glass.h"
#include <dlfcn.h>
#include <pthread.h>

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_shot_editor(NSString *scene, BOOL dark);
#endif

static pthread_mutex_t g_se_lock = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_se_gen = 0;
static int g_se_open = 0;

static void se_set_open_if_gen(uint64_t gen, int val) {
    BOOL wake = NO;
    pthread_mutex_lock(&g_se_lock);
    if (g_se_gen == gen && g_se_open != val) { g_se_open = val; wake = YES; }
    pthread_mutex_unlock(&g_se_lock);
#ifndef HEX_PARITY_SNAPSHOT
    if (wake) hex_mac_wake_ui();
#else
    (void)wake;
#endif
}
static uint64_t se_gen_now(void) { pthread_mutex_lock(&g_se_lock); uint64_t g = g_se_gen; pthread_mutex_unlock(&g_se_lock); return g; }

static bool se_write_atomic_file(const char *path, const uint8_t *data, size_t len) {
    if (!path || !path[0] || !data || len == 0) return false;
#ifndef HEX_PARITY_SNAPSHOT
    return hex_mac_write_file_atomic((const uint8_t *)path, (uint64_t)strlen(path), data, (uint64_t)len, 128u * 1024u * 1024u, 1) != 0;
#else
    NSString *p = [NSString stringWithUTF8String:path];
    return p && [[NSData dataWithBytesNoCopy:(void *)data length:len freeWhenDone:NO] writeToFile:p atomically:YES];
#endif
}

typedef NS_ENUM(NSInteger, SeDragKind) { SE_DRAG_NONE = 0, SE_DRAG_DRAW, SE_DRAG_MOVE, SE_DRAG_RESIZE, SE_DRAG_CROP, SE_DRAG_SLIDER };

@protocol HexShotEditorDelegate <NSObject>
- (void)editorDidRequestCopy;
- (void)editorDidRequestSave;
- (void)editorDidRequestSaveAs;
- (void)editorDidRequestPin;
- (void)editorDidRequestReveal;
- (void)editorDidRequestClose;
@end

@interface HexShotEditorView : NSView <NSTextFieldDelegate> {
@public
    SeState _st;
    SeHitList _hits;
    CGRect _triggers[SE_PK_COUNT], _sliderTrack, _moreRect, _commentInR, _sendInR, _scrollR;
    SeLayout _layout;
    BOOL _forceDarkSet, _forceDark;
    CGImageRef _image;
}
@property (nonatomic, weak) id<HexShotEditorDelegate> delegate;
@property (nonatomic, strong) NSMutableArray<SeMark *> *marks;
@property (nonatomic, strong) NSMutableArray<SeUndoEntry *> *undoStack, *redoStack;
@property (nonatomic, strong) SeMark *draftMark;
@property (nonatomic, copy) NSString *commentDraft, *sendQuery;
@property (nonatomic, strong) NSArray<SeSendRow *> *sendFixtureRows;
@property (nonatomic, strong) NSTextField *inlineField;
@property (nonatomic, strong) HexSePanes *glass;
@property (nonatomic, strong) CALayer *toolPill;
@property (nonatomic, strong) NSTrackingArea *trackArea;
@property (nonatomic) SeDragKind dragKind;
@property (nonatomic) int dragHandle;
@property (nonatomic) CGPoint dragStartShot;
@property (nonatomic) CGRect dragStartRect;
@property (nonatomic, strong) NSArray<NSValue *> *dragStartPts;
@property (nonatomic) BOOL dragPushedUndo;
@end

@implementation HexShotEditorView
- (instancetype)initWithFrame:(NSRect)frame {
    if (!(self = [super initWithFrame:frame])) return nil;
    self.wantsLayer = YES;
    _marks = [NSMutableArray array]; _undoStack = [NSMutableArray array]; _redoStack = [NSMutableArray array];
    _commentDraft = @""; _sendQuery = @"";
    memset(&_st, 0, sizeof(_st));
    _st.tool = SE_TOOL_ARROW; _st.dim = 40; _st.zoom = 1.0; _st.shotScale = 2.0;
    _st.selectedIdx = -1; _st.commentMarkIdx = -1; _st.editingTextIdx = -1;
    for (int i = 0; i < SE_TOOL_COUNT; i++) _st.toolStyles[i] = se_style_default();
    _st.toolStyles[SE_TOOL_HIGHLIGHT] = se_style_highlight();
    _st.toolStyles[SE_TOOL_TEXT] = se_style_text();
    return self;
}
- (void)dealloc { if (_image) CGImageRelease(_image); }
- (BOOL)isFlipped { return YES; }
- (BOOL)isDarkEffective {
    if (_forceDarkSet) return _forceDark;
    return [[self.effectiveAppearance bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]] isEqualToString:NSAppearanceNameDarkAqua];
}
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_st.snapshotMode) return;
    if (self.trackArea) [self removeTrackingArea:self.trackArea];
    self.trackArea = [[NSTrackingArea alloc] initWithRect:self.bounds options:(NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect) owner:self userInfo:nil];
    [self addTrackingArea:self.trackArea];
}
- (void)setCGImage:(CGImageRef)img scale:(CGFloat)scale {
    [self commitInlineInput:NO];
    if (_image) { CGImageRelease(_image); _image = NULL; }
    if (img) _image = CGImageRetain(img);
    [_marks removeAllObjects]; [_undoStack removeAllObjects]; [_redoStack removeAllObjects];
    _draftMark = nil; _st.hasCrop = NO; _st.crop = CGRectZero; _st.zoom = 1.0;
    _st.selectedIdx = -1; _st.popup = SE_POPUP_NONE; _st.commentMarkIdx = -1;
    _st.shotScale = scale > 0.0 ? scale : 1.0; _st.canUndo = NO; _st.canRedo = NO; _st.copiedFlash = NO; _st.savedFlash = NO;
    self.needsDisplay = YES;
}
- (CGSize)shotPx { return _image ? CGSizeMake((CGFloat)CGImageGetWidth(_image), (CGFloat)CGImageGetHeight(_image)) : CGSizeMake(1, 1); }
- (void)syncHistoryFlags { _st.canUndo = (_undoStack.count > 0); _st.canRedo = (_redoStack.count > 0); }
- (SeUndoEntry *)captureUndo {
    SeUndoEntry *e = [[SeUndoEntry alloc] init]; NSMutableArray *cp = [NSMutableArray arrayWithCapacity:_marks.count];
    for (SeMark *m in _marks) [cp addObject:[m copy]];
    e.marks = cp; e.hasCrop = _st.hasCrop; e.crop = _st.crop; e.dim = _st.dim; e.selectedIdx = _st.selectedIdx; return e;
}
- (void)pushUndo {
    [_undoStack addObject:[self captureUndo]];
    if ((NSInteger)_undoStack.count > SE_MAX_UNDO) [_undoStack removeObjectAtIndex:0];
    [_redoStack removeAllObjects]; [self syncHistoryFlags];
}
- (void)restoreUndo:(SeUndoEntry *)e {
    _marks = [NSMutableArray arrayWithCapacity:e.marks.count];
    for (SeMark *m in e.marks) [_marks addObject:[m copy]];
    _st.hasCrop = e.hasCrop; _st.crop = e.crop; _st.dim = e.dim;
    _st.selectedIdx = (e.selectedIdx >= 0 && (NSUInteger)e.selectedIdx < _marks.count) ? e.selectedIdx : -1;
    _st.popup = SE_POPUP_NONE; [self syncHistoryFlags]; [self removeInlineField]; self.needsDisplay = YES;
}
- (void)undoAction {
    if (_st.isTyping) { [self commitInlineInput:NO]; return; }
    if (!_undoStack.count) return;
    [_redoStack addObject:[self captureUndo]]; SeUndoEntry *e = _undoStack.lastObject; [_undoStack removeLastObject]; [self restoreUndo:e];
}
- (void)redoAction {
    if (!_redoStack.count) return;
    [_undoStack addObject:[self captureUndo]]; SeUndoEntry *e = _redoStack.lastObject; [_redoStack removeLastObject]; [self restoreUndo:e];
}
- (void)pickTool:(SeTool)tool {
    [self commitInlineInput:YES]; _st.popup = SE_POPUP_NONE; _st.popupScrollY = 0;
    if (tool != SE_TOOL_SELECT) _st.selectedIdx = -1;
    _st.tool = tool; self.needsDisplay = YES;
}
- (void)deleteSelected {
    if (_st.selectedIdx < 0 || (NSUInteger)_st.selectedIdx >= _marks.count) return;
    [self pushUndo]; [_marks removeObjectAtIndex:(NSUInteger)_st.selectedIdx]; _st.selectedIdx = -1;
    if (_st.popup == SE_POPUP_COMMENT) { _st.popup = SE_POPUP_NONE; [self removeInlineField]; }
    self.needsDisplay = YES;
}
- (void)clearAll {
    if (!_marks.count && !_st.hasCrop) return;
    [self commitInlineInput:NO]; [self pushUndo]; [_marks removeAllObjects];
    _st.hasCrop = NO; _st.crop = CGRectZero; _st.selectedIdx = -1; _st.popup = SE_POPUP_NONE; self.needsDisplay = YES;
}
- (void)zoomBy:(CGFloat)factor reset:(BOOL)reset { _st.zoom = reset ? 1.0 : fmin(fmax(_st.zoom * factor, 0.5), 4.0); self.needsDisplay = YES; }
- (void)flash:(BOOL)copied { // says it worked, on the button that did it
    if (copied) _st.copiedFlash = YES; else _st.savedFlash = YES;
    self.needsDisplay = YES;
    __weak HexShotEditorView *ws = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(1.4 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
        HexShotEditorView *ss = ws; if (!ss) return;
        if (copied) ss->_st.copiedFlash = NO; else ss->_st.savedFlash = NO;
        ss.needsDisplay = YES;
    });
}
- (void)applyStyle:(SeStyle)ns pushUndo:(BOOL)pu {
    if (_st.isTyping) { _st.typingStyle = ns; [self syncInlineFieldFrame]; self.needsDisplay = YES; return; }
    if (_st.selectedIdx >= 0 && (NSUInteger)_st.selectedIdx < _marks.count) { if (pu) [self pushUndo]; _marks[(NSUInteger)_st.selectedIdx].style = ns; }
    else _st.toolStyles[_st.tool] = ns;
    self.needsDisplay = YES;
}

// ---- Inline NSTextField (Text, Comment, Send search) ----
- (void)removeInlineField { if (self.inlineField) { self.inlineField.delegate = nil; [self.inlineField removeFromSuperview]; self.inlineField = nil; } }
- (void)mountInline:(NSString *)txt ph:(NSString *)ph frame:(CGRect)r font:(NSFont *)f color:(NSColor *)col selAll:(BOOL)sa {
    [self removeInlineField]; if (_st.snapshotMode) return;
    NSTextField *tf = [[NSTextField alloc] initWithFrame:r];
    tf.bordered = NO; tf.drawsBackground = NO; tf.focusRingType = NSFocusRingTypeNone;
    tf.font = f; tf.textColor = col; tf.placeholderString = ph ?: @""; tf.stringValue = txt ?: @"";
    tf.cell.usesSingleLineMode = YES; tf.cell.wraps = NO; tf.cell.scrollable = YES; tf.delegate = self;
    [self addSubview:tf]; self.inlineField = tf; [self.window makeFirstResponder:tf]; if (sa) [tf selectText:nil];
}
- (void)syncInlineFieldFrame {
    if (!self.inlineField) return;
    if (_st.isTyping) {
        CGFloat fsz = (CGFloat)_st.typingStyle.size * _layout.scale * _layout.fit; NSFont *f = se_mark_font(_st.typingStyle.text, fsz);
        CGFloat ox = _layout.panel.origin.x + _layout.image.origin.x + (_st.typingAt.x - _layout.viewport.origin.x) * _layout.fit;
        CGFloat oy = _layout.panel.origin.y + _layout.image.origin.y + (_st.typingAt.y - _layout.viewport.origin.y) * _layout.fit;
        self.inlineField.font = f; self.inlineField.textColor = se_nscolor(se_rgba(_st.typingStyle.color, 1));
        self.inlineField.frame = CGRectMake(ox, oy, fmax(se_measure_text(self.inlineField.stringValue, f) + fsz + 16.0, 96.0), fsz * 1.25 + 4.0);
    } else if (_st.popup == SE_POPUP_COMMENT && !CGRectIsEmpty(_commentInR)) self.inlineField.frame = CGRectMake(_commentInR.origin.x, _commentInR.origin.y + 4, _commentInR.size.width, 20);
    else if (_st.popup == SE_POPUP_SEND && !CGRectIsEmpty(_sendInR)) self.inlineField.frame = CGRectMake(_sendInR.origin.x, _sendInR.origin.y + 6, _sendInR.size.width, 20);
}
- (void)beginTextAt:(CGPoint)shotPt editIndex:(NSInteger)idx {
    [self commitInlineInput:YES]; _st.popup = SE_POPUP_NONE; _st.isTyping = YES; _st.editingTextIdx = idx;
    NSString *init = @"";
    if (idx >= 0 && (NSUInteger)idx < _marks.count) { SeMark *m = _marks[(NSUInteger)idx]; _st.typingAt = m.points[0].pointValue; _st.typingStyle = m.style; init = m.text; }
    else { _st.typingAt = shotPt; _st.typingStyle = _st.toolStyles[SE_TOOL_TEXT]; }
    _layout = se_compute_layout(&_st, _marks, self.bounds.size, [self shotPx]);
    CGFloat fsz = (CGFloat)_st.typingStyle.size * _layout.scale * _layout.fit;
    [self mountInline:init ph:@"Type…" frame:CGRectMake(0, 0, 120, fsz * 1.25) font:se_mark_font(_st.typingStyle.text, fsz) color:se_nscolor(se_rgba(_st.typingStyle.color, 1)) selAll:(idx >= 0)];
    [self syncInlineFieldFrame]; self.needsDisplay = YES;
}
- (void)openCommentFor:(NSInteger)idx {
    if (idx < 0 || (NSUInteger)idx >= _marks.count) return;
    SeMark *m = _marks[(NSUInteger)idx]; if (m.tool != SE_TOOL_ARROW || !m.points.count) return;
    [self commitInlineInput:YES]; _st.popup = SE_POPUP_COMMENT; _st.commentMarkIdx = idx; _st.selectedIdx = idx;
    self.commentDraft = m.comment ?: @"";
    _layout = se_compute_layout(&_st, _marks, self.bounds.size, [self shotPx]);
    CGPoint t = m.points[0].pointValue;
    CGPoint anc = CGPointMake(_layout.panel.origin.x + _layout.image.origin.x + (t.x - _layout.viewport.origin.x) * _layout.fit,
                              _layout.panel.origin.y + _layout.image.origin.y + (t.y - _layout.viewport.origin.y) * _layout.fit);
    BOOL full = m.comment.length > 0;
    _commentInR = se_comment_input_rect(se_comment_bubble_rect(self.bounds.size, _layout, anc, full), full);
    [self mountInline:self.commentDraft ph:@"Add a comment…" frame:CGRectMake(_commentInR.origin.x, _commentInR.origin.y + 4, _commentInR.size.width, 20)
                 font:hg_font(HG_F_LEAD) color:hg_ink([self isDarkEffective], HG_INK) selAll:YES];
    self.needsDisplay = YES;
}
- (void)openSendPopover {
    if (_st.popup == SE_POPUP_SEND) { _st.popup = SE_POPUP_NONE; [self removeInlineField]; self.needsDisplay = YES; return; }
    [self commitInlineInput:YES]; _st.popup = SE_POPUP_SEND; _st.sendSelected = 0; self.sendQuery = @"";
    _layout = se_compute_layout(&_st, _marks, self.bounds.size, [self shotPx]);
    _sendInR = se_send_input_rect(se_send_rect(self.bounds.size, _layout, se_filter_send_rows(_sendFixtureRows, _sendQuery).count));
    [self mountInline:@"" ph:@"Search actions…" frame:CGRectMake(_sendInR.origin.x, _sendInR.origin.y + 6, _sendInR.size.width, 20)
                 font:hg_font(HG_F_LEAD) color:hg_ink([self isDarkEffective], HG_INK) selAll:NO];
    self.needsDisplay = YES;
}
- (void)commitInlineInput:(BOOL)save {
    NSString *trimmed = [(self.inlineField ? self.inlineField.stringValue : self.commentDraft) ?: @"" stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
    if (_st.isTyping) {
        _st.toolStyles[SE_TOOL_TEXT] = _st.typingStyle;
        if (save && trimmed.length) {
            [self pushUndo];
            if (_st.editingTextIdx >= 0 && (NSUInteger)_st.editingTextIdx < _marks.count) {
                _marks[(NSUInteger)_st.editingTextIdx].text = trimmed; _marks[(NSUInteger)_st.editingTextIdx].style = _st.typingStyle;
            } else if ((NSInteger)_marks.count < SE_MAX_MARKS) {
                SeMark *m = [SeMark markWithTool:SE_TOOL_TEXT at:_st.typingAt style:_st.typingStyle]; m.text = trimmed; [_marks addObject:m];
            }
        }
        _st.isTyping = NO; _st.editingTextIdx = -1;
    } else if (_st.popup == SE_POPUP_COMMENT) {
        if (save && _st.commentMarkIdx >= 0 && (NSUInteger)_st.commentMarkIdx < _marks.count && ![_marks[(NSUInteger)_st.commentMarkIdx].comment isEqualToString:trimmed]) {
            [self pushUndo]; _marks[(NSUInteger)_st.commentMarkIdx].comment = trimmed;
        }
        _st.popup = SE_POPUP_NONE; _st.commentMarkIdx = -1; self.commentDraft = @"";
    } else if (_st.popup == SE_POPUP_SEND) {
        _st.popup = SE_POPUP_NONE; self.sendQuery = @"";
    } else { _st.popup = SE_POPUP_NONE; }
    [self removeInlineField]; self.needsDisplay = YES;
}
- (void)controlTextDidChange:(NSNotification *)n {
    if (n.object != self.inlineField) return;
    if (_st.popup == SE_POPUP_COMMENT) self.commentDraft = self.inlineField.stringValue;
    else if (_st.popup == SE_POPUP_SEND) { self.sendQuery = self.inlineField.stringValue; _st.sendSelected = 0; }
    else if (_st.isTyping) [self syncInlineFieldFrame];
    self.needsDisplay = YES;
}
- (BOOL)control:(NSControl *)c textView:(NSTextView *)tv doCommandBySelector:(SEL)sel {
    (void)c; (void)tv;
    if (sel == @selector(insertNewline:)) { if (_st.popup == SE_POPUP_SEND) [self executeSendRow:_st.sendSelected]; else [self commitInlineInput:YES]; return YES; }
    if (sel == @selector(cancelOperation:)) { [self commitInlineInput:NO]; return YES; }
    if (_st.popup == SE_POPUP_SEND) {
        NSInteger cnt = (NSInteger)se_filter_send_rows(_sendFixtureRows, _sendQuery).count;
        if (sel == @selector(moveDown:) && cnt > 0) { _st.sendSelected = (_st.sendSelected + 1) % cnt; self.needsDisplay = YES; return YES; }
        if (sel == @selector(moveUp:) && cnt > 0) { _st.sendSelected = (_st.sendSelected + cnt - 1) % cnt; self.needsDisplay = YES; return YES; }
    }
    return NO;
}
- (void)executeSendRow:(NSInteger)idx {
    NSArray<SeSendRow *> *rows = se_filter_send_rows(_sendFixtureRows, _sendQuery);
    if (idx < 0 || (NSUInteger)idx >= rows.count) return;
    NSInteger act = rows[(NSUInteger)idx].actionId; [self commitInlineInput:NO];
    if (act == SE_SEND_ACT_COPY) [self.delegate editorDidRequestCopy];
    else if (act == SE_SEND_ACT_SAVE_AS) [self.delegate editorDidRequestSaveAs];
    else if (act == SE_SEND_ACT_PIN) [self.delegate editorDidRequestPin];
    else if (act == SE_SEND_ACT_REVEAL) [self.delegate editorDidRequestReveal];
}
- (BOOL)handleEscape {
    if (_st.isTyping || _st.popup != SE_POPUP_NONE) { [self commitInlineInput:NO]; return YES; }
    if (_st.selectedIdx >= 0) { _st.selectedIdx = -1; self.needsDisplay = YES; return YES; }
    if (_st.tool == SE_TOOL_CROP) { _st.tool = SE_TOOL_SELECT; self.needsDisplay = YES; return YES; }
    return NO;
}
- (BOOL)handleReturn {
    if (_st.popup == SE_POPUP_SEND) { [self executeSendRow:_st.sendSelected]; return YES; }
    if (_st.isTyping || _st.popup == SE_POPUP_COMMENT) { [self commitInlineInput:YES]; return YES; }
    if (_st.tool == SE_TOOL_CROP) { _st.tool = SE_TOOL_SELECT; self.needsDisplay = YES; return YES; }
    return NO;
}

// ---- Drawing. The picture and Copy are this view's; the rest of the toolbar and the popovers are on glass over it ----
- (void)drawPopupsIn:(CGContextRef)ctx {
    BOOL plan = ctx == NULL;
    se_draw_popups(ctx, self.bounds.size, &_st, _marks, self.commentDraft, self.sendQuery,
                   _st.popup == SE_POPUP_SEND ? se_filter_send_rows(_sendFixtureRows, _sendQuery) : nil, _layout, plan ? &_hits : NULL,
                   _triggers, _moreRect, plan ? &_commentInR : NULL, plan ? &_sendInR : NULL, plan ? &_scrollR : NULL);
}
- (void)plan { // where everything is and what a click there does
    _st.dark = [self isDarkEffective]; _hits.count = 0; _sliderTrack = CGRectZero;
    _layout = se_compute_layout(&_st, _marks, self.bounds.size, [self shotPx]);
    se_draw_comment_pins(NULL, &_st, _marks, _layout, &_hits);
    for (int i = 0; i < SE_PLATE_COUNT; i++) se_draw_plate(NULL, i, &_st, _marks, _layout, &_hits, _triggers, &_sliderTrack, &_moreRect);
    se_draw_copy(NULL, &_st, _layout, &_hits);
    [self drawPopupsIn:NULL];
}
- (void)viewWillDraw {
    [super viewWillDraw];
    [self plan];
    if (_st.snapshotMode) return;
    if (!self.glass || self.glass->dark != _st.dark) {
        [self.glass removeFromSuperview];
        __weak HexShotEditorView *ws = self;
        self.glass = [[HexSePanes alloc] initWithFrame:self.bounds dark:_st.dark count:SE_GLASS_COUNT specs:SE_GLASS behind:NO paint:^(CGContextRef ctx, int which) {
            HexShotEditorView *ss = ws;
            if (ss && which == SE_POPOVER) [ss drawPopupsIn:ctx];
            else if (ss) se_draw_plate(ctx, which, &ss->_st, ss.marks, ss->_layout, NULL, NULL, NULL, NULL);
        }];
        [self addSubview:self.glass positioned:NSWindowBelow relativeTo:self.inlineField];
        self.toolPill = se_tool_pill(self.glass);
    }
    for (int i = 0; i < SE_PLATE_COUNT; i++) [self.glass place:i at:se_plate_at(_layout, i) radius:SE_TOOLS_H * 0.5 kind:0];
    CGRect pop = CGRectZero;
    for (int i = 0; i < _hits.count; i++) if (_hits.items[i].tag == SE_HIT_POPUP_SHELL) pop = _hits.items[i].rect;
    [self.glass place:SE_POPOVER at:pop radius:HG_POP_R kind:_st.popup == SE_POPUP_PICKER ? 100 + (NSInteger)_st.openPicker : (NSInteger)_st.popup];
    se_slide_pill(self.toolPill, _st.tool);
    if (_dragKind == SE_DRAG_NONE || _dragKind == SE_DRAG_SLIDER) [self.glass redraw];
}
- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext; if (!ctx) return;
    BOOL flat = _st.snapshotMode;
    if (flat) [self plan];
    SePal pal = se_palette(_st.dark);
    CGContextSaveGState(ctx);
    CGContextSetAllowsAntialiasing(ctx, true); CGContextSetShouldAntialias(ctx, true); CGContextSetAllowsFontSmoothing(ctx, false);
    if (flat) hg_draw_sheet(ctx, _layout.panel, SE_PANEL_RADIUS, _st.dark);
    CGContextSaveGState(ctx);
    hg_clip(ctx, _layout.panel, SE_PANEL_RADIUS); // a picture that is zoomed in runs under the glass, and stops at the edge
    hg_fill(ctx, _layout.panel, 0.0, se_nscolor(pal.window));

    CGRect ir = CGRectOffset(_layout.image, _layout.panel.origin.x, _layout.panel.origin.y);
    CGContextSaveGState(ctx); hg_clip(ctx, ir, SE_INNER_RADIUS);
    hg_fill(ctx, ir, 0.0, hg_ink(_st.dark, 0.06));
    if (_image) {
        CGContextSaveGState(ctx);
        CGContextTranslateCTM(ctx, ir.origin.x - _layout.viewport.origin.x * _layout.fit, ir.origin.y - _layout.viewport.origin.y * _layout.fit);
        CGFloat fw = _layout.shotPx.width * _layout.fit, fh = _layout.shotPx.height * _layout.fit;
        CGContextSaveGState(ctx); CGContextTranslateCTM(ctx, 0, fh); CGContextScaleCTM(ctx, 1, -1);
        CGContextSetInterpolationQuality(ctx, kCGInterpolationHigh);
        CGContextDrawImage(ctx, CGRectMake(0, 0, fw, fh), _image);
        CGContextRestoreGState(ctx);
        for (NSUInteger i = 0; i < _marks.count; i++)
            if (!(_st.isTyping && _st.editingTextIdx == (NSInteger)i)) se_draw_mark(ctx, _marks[i], _image, _layout.shotPx, _layout.fit, _layout.scale, _st.dim);
        if (_draftMark) se_draw_mark(ctx, _draftMark, _image, _layout.shotPx, _layout.fit, _layout.scale, _st.dim);
        se_draw_selection(ctx, &_st, _marks, _layout.fit, _layout.scale);
        CGContextRestoreGState(ctx);
    }
    CGContextRestoreGState(ctx);
    hg_stroke(ctx, ir, SE_INNER_RADIUS, 0.5, hg_ink(_st.dark, 0.16));
    se_draw_crop_overlay(ctx, &_st, _layout);
    se_draw_comment_pins(ctx, &_st, _marks, _layout, NULL);
    CGContextRestoreGState(ctx);
    hg_stroke(ctx, _layout.panel, SE_PANEL_RADIUS, 0.5, se_nscolor(pal.edge));
    for (int i = 0; flat && i < SE_PLATE_COUNT; i++) {
        CGRect r = se_plate_at(_layout, i);
        if (CGRectIsEmpty(r)) continue;
        hg_fill(ctx, r, SE_TOOLS_H * 0.5, se_nscolor(pal.plate));
        hg_stroke(ctx, r, SE_TOOLS_H * 0.5, 0.5, se_nscolor(pal.edge));
        se_draw_plate(ctx, i, &_st, _marks, _layout, NULL, NULL, NULL, NULL);
    }
    se_draw_copy(ctx, &_st, _layout, NULL);
    if (flat) [self drawPopupsIn:ctx];
    CGContextRestoreGState(ctx);
}

// ---- Pointer & scroll interaction ----
- (CGPoint)shotPointFromView:(CGPoint)vp {
    CGFloat ox = _layout.panel.origin.x + _layout.image.origin.x, oy = _layout.panel.origin.y + _layout.image.origin.y;
    return CGPointMake(fmin(fmax(_layout.viewport.origin.x + (vp.x - ox) / fmax(_layout.fit, 1e-4), 0), _layout.shotPx.width),
                       fmin(fmax(_layout.viewport.origin.y + (vp.y - oy) / fmax(_layout.fit, 1e-4), 0), _layout.shotPx.height));
}
- (void)updateSliderAt:(CGPoint)vp {
    if (_sliderTrack.size.width <= 1.0) return;
    BOOL isDim = (se_active_tool(&_st, _marks) == SE_TOOL_SPOTLIGHT);
    CGFloat f = fmin(fmax((vp.x - _sliderTrack.origin.x - SE_SLIDER_KNOB * 0.5) / fmax(_sliderTrack.size.width - SE_SLIDER_KNOB, 1.0), 0), 1);
    uint8_t val = (uint8_t)llround((isDim ? 0 : 1) + f * (isDim ? 95 : 99));
    if (isDim) { _st.dim = val; self.needsDisplay = YES; }
    else { SeStyle s = se_active_style(&_st, _marks); s.strength = val; [self applyStyle:s pushUndo:NO]; }
}
- (void)handleHit:(int)tag at:(CGPoint)vp {
    if (tag >= SE_HIT_TOOL_BASE && tag < SE_HIT_TOOL_BASE + SE_TOOL_COUNT) { [self pickTool:(SeTool)(tag - SE_HIT_TOOL_BASE)]; return; }
    if (tag >= SE_HIT_PICKER_BASE && tag < SE_HIT_PICKER_BASE + SE_PK_COUNT) {
        SePickerKind pk = (SePickerKind)(tag - SE_HIT_PICKER_BASE);
        if (_st.popup == SE_POPUP_PICKER && _st.openPicker == pk) _st.popup = SE_POPUP_NONE;
        else { if (_st.popup != SE_POPUP_PICKER) [self commitInlineInput:YES]; _st.popup = SE_POPUP_PICKER; _st.openPicker = pk; _st.popupScrollY = 0; }
        self.needsDisplay = YES; return;
    }
    if (tag == SE_HIT_TOGGLE_FILL) { SeStyle s = se_active_style(&_st, _marks); s.filled = !s.filled; [self applyStyle:s pushUndo:YES]; return; }
    if (tag == SE_HIT_TOGGLE_COMMENT) {
        if (_st.selectedIdx >= 0 && (NSUInteger)_st.selectedIdx < _marks.count && _marks[(NSUInteger)_st.selectedIdx].tool == SE_TOOL_ARROW) [self openCommentFor:_st.selectedIdx];
        else { _st.arrowComment = !_st.arrowComment; self.needsDisplay = YES; }
        return;
    }
    if (tag == SE_HIT_SLIDER) { [self pushUndo]; _dragKind = SE_DRAG_SLIDER; [self updateSliderAt:vp]; return; }
    if (tag == SE_HIT_CROP_RESET && _st.hasCrop) { [self pushUndo]; _st.hasCrop = NO; _st.crop = CGRectZero; self.needsDisplay = YES; return; }
    if (tag == SE_HIT_CROP_DONE) { _st.tool = SE_TOOL_SELECT; self.needsDisplay = YES; return; }
    if (tag == SE_HIT_UNDO || tag == SE_HIT_MORE_UNDO) { [self undoAction]; return; }
    if (tag == SE_HIT_REDO || tag == SE_HIT_MORE_REDO) { [self redoAction]; return; }
    if (tag == SE_HIT_COPY) { [self.delegate editorDidRequestCopy]; return; }
    if (tag == SE_HIT_SEND) { [self openSendPopover]; return; }
    if (tag == SE_HIT_MORE) {
        if (_st.popup == SE_POPUP_MORE || _st.popup == SE_POPUP_MARKS) _st.popup = SE_POPUP_NONE;
        else { [self commitInlineInput:YES]; _st.popup = SE_POPUP_MORE; _st.popupScrollY = 0; }
        self.needsDisplay = YES; return;
    }
    if (tag == SE_HIT_MORE_MARKS) { _st.popup = SE_POPUP_MARKS; _st.popupScrollY = 0; self.needsDisplay = YES; return; }
    if (tag == SE_HIT_MORE_DELETE) { _st.popup = SE_POPUP_NONE; [self deleteSelected]; return; }
    if (tag == SE_HIT_MORE_CLEAR) { [self clearAll]; return; }
    if (tag == SE_HIT_MORE_SAVE) { _st.popup = SE_POPUP_NONE; self.needsDisplay = YES; [self.delegate editorDidRequestSave]; return; }
    if (tag == SE_HIT_MORE_PIN) { _st.popup = SE_POPUP_NONE; self.needsDisplay = YES; [self.delegate editorDidRequestPin]; return; }
    if (tag == SE_HIT_MORE_REVEAL) { _st.popup = SE_POPUP_NONE; self.needsDisplay = YES; [self.delegate editorDidRequestReveal]; return; }
    if (tag == SE_HIT_MORE_CLOSE) { [self commitInlineInput:YES]; [self.delegate editorDidRequestClose]; return; }
    if (tag == SE_HIT_COMMENT_DELETE) { self.commentDraft = @""; if (self.inlineField) self.inlineField.stringValue = @""; [self commitInlineInput:YES]; return; }
    if (tag == SE_HIT_COMMENT_SAVE) { [self commitInlineInput:YES]; return; }
    if (tag >= SE_HIT_PIN_BASE && tag < SE_HIT_POPUP_SHELL) { [self openCommentFor:tag - SE_HIT_PIN_BASE]; return; }
    if (tag >= SE_HIT_CHOICE_BASE && tag < SE_HIT_COMMENT_DELETE) {
        SeStyle s = se_apply_picker_choice(_st.openPicker, se_active_tool(&_st, _marks), se_active_style(&_st, _marks), tag - SE_HIT_CHOICE_BASE);
        _st.popup = SE_POPUP_NONE; [self applyStyle:s pushUndo:YES]; return;
    }
    if (tag >= SE_HIT_MARK_PICK_BASE && tag < SE_HIT_MARK_DEL_BASE) { _st.tool = SE_TOOL_SELECT; _st.selectedIdx = tag - SE_HIT_MARK_PICK_BASE; _st.popup = SE_POPUP_NONE; self.needsDisplay = YES; return; }
    if (tag >= SE_HIT_MARK_DEL_BASE && tag < SE_HIT_SEND_ROW_BASE) {
        NSInteger i = tag - SE_HIT_MARK_DEL_BASE;
        if (i >= 0 && (NSUInteger)i < _marks.count) { [self pushUndo]; [_marks removeObjectAtIndex:(NSUInteger)i]; if (_st.selectedIdx == i) _st.selectedIdx = -1; else if (_st.selectedIdx > i) _st.selectedIdx--; }
        self.needsDisplay = YES; return;
    }
    if (tag >= SE_HIT_SEND_ROW_BASE && tag < SE_HIT_SEND_INPUT) [self executeSendRow:tag - SE_HIT_SEND_ROW_BASE];
}
- (void)mouseDown:(NSEvent *)ev {
    CGPoint vp = [self convertPoint:ev.locationInWindow fromView:nil];
    _dragKind = SE_DRAG_NONE; _dragPushedUndo = NO;
    int tag = se_hit_test(&_hits, vp, NULL);
    if (tag != SE_HIT_NONE && tag != SE_HIT_POPUP_SHELL && tag != SE_HIT_SEND_INPUT) { [self handleHit:tag at:vp]; return; }
    if (_st.popup != SE_POPUP_NONE) { if (se_hit_in_popup(&_hits, vp)) return; [self commitInlineInput:YES]; }
    if (_st.isTyping) { [self commitInlineInput:YES]; return; }
    CGRect ir = CGRectOffset(_layout.image, _layout.panel.origin.x, _layout.panel.origin.y);
    if (!CGRectContainsPoint(CGRectInset(ir, -(_st.tool == SE_TOOL_CROP ? 12 : 4), -(_st.tool == SE_TOOL_CROP ? 12 : 4)), vp)) {
        if (_st.hasWindow && self.window) [self.window performWindowDragWithEvent:ev];
        return;
    }
    CGPoint sp = [self shotPointFromView:vp]; _dragStartShot = sp;
    if (_st.tool == SE_TOOL_CROP) {
        CGRect cr = _st.hasCrop ? _st.crop : CGRectMake(0, 0, _layout.shotPx.width, _layout.shotPx.height);
        int h = se_hit_crop_handle(cr, sp, _layout.fit);
        _dragKind = SE_DRAG_CROP; _dragHandle = (h >= 0) ? h : 4; _dragStartRect = (h >= 0) ? cr : CGRectMake(sp.x, sp.y, 0, 0);
        if (h < 0) { [self pushUndo]; _dragPushedUndo = YES; _st.hasCrop = YES; _st.crop = _dragStartRect; }
        return;
    }
    if (_st.tool == SE_TOOL_TEXT) { [self beginTextAt:sp editIndex:-1]; return; }
    if (_st.tool == SE_TOOL_SELECT) {
        if (_st.selectedIdx >= 0 && (NSUInteger)_st.selectedIdx < _marks.count) {
            SeMark *sel = _marks[(NSUInteger)_st.selectedIdx]; int h = se_hit_mark_handle(sel, sp, _layout.fit, _layout.scale);
            if (h >= 0) { _dragKind = SE_DRAG_RESIZE; _dragHandle = h; _dragStartRect = [sel boundsWithScale:_layout.scale]; _dragStartPts = [sel.points copy]; return; }
        }
        NSInteger hit = se_hit_test_marks(_marks, sp, _layout.scale); _st.selectedIdx = hit; self.needsDisplay = YES;
        if (hit >= 0) {
            SeMark *m = _marks[(NSUInteger)hit];
            if (ev.clickCount == 2 && m.tool == SE_TOOL_TEXT) { [self beginTextAt:m.points[0].pointValue editIndex:hit]; return; }
            _dragKind = SE_DRAG_MOVE; _dragStartPts = [m.points copy];
        }
        return;
    }
    if ((NSInteger)_marks.count >= SE_MAX_MARKS) return;
    _dragKind = SE_DRAG_DRAW; self.draftMark = [SeMark markWithTool:_st.tool at:sp style:_st.toolStyles[_st.tool]]; self.needsDisplay = YES;
}
- (void)mouseDragged:(NSEvent *)ev {
    CGPoint vp = [self convertPoint:ev.locationInWindow fromView:nil];
    if (_dragKind == SE_DRAG_SLIDER) { [self updateSliderAt:vp]; return; }
    CGPoint sp = [self shotPointFromView:vp];
    if (_dragKind == SE_DRAG_DRAW && _draftMark) {
        if (_draftMark.tool == SE_TOOL_PEN) {
            if ((NSInteger)_draftMark.points.count < SE_MAX_POINTS && hypot(sp.x - _draftMark.points.lastObject.pointValue.x, sp.y - _draftMark.points.lastObject.pointValue.y) >= 1.5)
                [_draftMark.points addObject:[NSValue valueWithPoint:sp]];
        } else if (_draftMark.points.count >= 2) _draftMark.points[1] = [NSValue valueWithPoint:sp];
    } else if (_dragKind == SE_DRAG_MOVE && _st.selectedIdx >= 0 && (NSUInteger)_st.selectedIdx < _marks.count) {
        CGFloat dx = sp.x - _dragStartShot.x, dy = sp.y - _dragStartShot.y;
        if (!_dragPushedUndo && hypot(dx, dy) > 1.0) { [self pushUndo]; _dragPushedUndo = YES; }
        SeMark *m = _marks[(NSUInteger)_st.selectedIdx];
        for (NSUInteger i = 0; i < _dragStartPts.count && i < m.points.count; i++) {
            CGPoint o = _dragStartPts[i].pointValue; m.points[i] = [NSValue valueWithPoint:CGPointMake(o.x + dx, o.y + dy)];
        }
    } else if (_dragKind == SE_DRAG_RESIZE && _st.selectedIdx >= 0 && (NSUInteger)_st.selectedIdx < _marks.count) {
        if (!_dragPushedUndo) { [self pushUndo]; _dragPushedUndo = YES; }
        SeMark *m = _marks[(NSUInteger)_st.selectedIdx];
        if (m.tool == SE_TOOL_LINE || m.tool == SE_TOOL_ARROW) m.points[_dragHandle == 0 ? 0 : m.points.count - 1] = [NSValue valueWithPoint:sp];
        else {
            CGFloat x0 = _dragStartRect.origin.x, y0 = _dragStartRect.origin.y, x1 = CGRectGetMaxX(_dragStartRect), y1 = CGRectGetMaxY(_dragStartRect);
            if (_dragHandle == 0 || _dragHandle == 3) x0 = sp.x; else x1 = sp.x;
            if (_dragHandle == 0 || _dragHandle == 1) y0 = sp.y; else y1 = sp.y;
            m.points[0] = [NSValue valueWithPoint:CGPointMake(fmin(x0, x1), fmin(y0, y1))];
            m.points[1] = [NSValue valueWithPoint:CGPointMake(fmax(x0, x1), fmax(y0, y1))];
        }
    } else if (_dragKind == SE_DRAG_CROP) {
        if (!_dragPushedUndo) { [self pushUndo]; _dragPushedUndo = YES; }
        _st.hasCrop = YES; _st.crop = se_drag_crop_rect(_dragStartRect, _dragStartShot, sp, _dragHandle, _layout.shotPx);
    } else return;
    self.needsDisplay = YES;
}
- (void)mouseUp:(NSEvent *)ev {
    (void)ev;
    if (_dragKind == SE_DRAG_DRAW && _draftMark) {
        BOOL keep = (_draftMark.tool == SE_TOOL_PEN) || (_draftMark.points.count >= 2 && hypot(_draftMark.points.lastObject.pointValue.x - _draftMark.points.firstObject.pointValue.x, _draftMark.points.lastObject.pointValue.y - _draftMark.points.firstObject.pointValue.y) >= 4.0 * _layout.scale);
        SeMark *added = keep ? _draftMark : nil; self.draftMark = nil;
        if (added) { [self pushUndo]; [_marks addObject:added]; if (added.tool == SE_TOOL_ARROW && _st.arrowComment) [self openCommentFor:(NSInteger)_marks.count - 1]; }
        self.needsDisplay = YES;
    }
    _dragKind = SE_DRAG_NONE;
}
- (void)mouseMoved:(NSEvent *)ev {
    CGPoint vp = [self convertPoint:ev.locationInWindow fromView:nil]; BOOL ptr = NO; int tag = se_hit_test(&_hits, vp, &ptr);
    if (tag != _st.hoverTag) { _st.hoverTag = tag; self.needsDisplay = YES; }
    if (ptr) { [[NSCursor pointingHandCursor] set]; return; }
    CGRect ir = CGRectOffset(_layout.image, _layout.panel.origin.x, _layout.panel.origin.y);
    if (CGRectContainsPoint(ir, vp) && _st.popup == SE_POPUP_NONE) [(_st.tool == SE_TOOL_TEXT ? [NSCursor IBeamCursor] : (_st.tool == SE_TOOL_SELECT ? [NSCursor arrowCursor] : [NSCursor crosshairCursor])) set];
    else [[NSCursor arrowCursor] set];
}
- (void)mouseExited:(NSEvent *)ev { (void)ev; if (_st.hoverTag != SE_HIT_NONE) { _st.hoverTag = SE_HIT_NONE; self.needsDisplay = YES; } }
- (void)scrollWheel:(NSEvent *)ev {
    if (!CGRectIsEmpty(_scrollR) && CGRectContainsPoint(_scrollR, [self convertPoint:ev.locationInWindow fromView:nil])) {
        _st.popupScrollY = fmax(0.0, _st.popupScrollY - ev.scrollingDeltaY); self.needsDisplay = YES;
    }
}
- (void)setFrameSize:(NSSize)sz { [super setFrameSize:sz]; _layout = se_compute_layout(&_st, _marks, sz, [self shotPx]); [self syncInlineFieldFrame]; self.needsDisplay = YES; }
@end

// ---- Borderless resizable window & controller ----
@interface HexShotEditorWindow : NSWindow @end
@implementation HexShotEditorWindow
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return YES; }
@end

@interface HexShotEditorController : NSObject <NSWindowDelegate, HexShotEditorDelegate>
@property (nonatomic, strong) HexShotEditorWindow *window;
@property (nonatomic, strong) HexShotEditorView *editorView;
@property (nonatomic, copy) NSString *filePath;
@property (nonatomic) uint64_t activeGen;
@property (nonatomic, strong) id keyMonitor;
@end

static HexShotEditorController *g_se_ctrl = nil;

@implementation HexShotEditorController
- (instancetype)init {
    if (!(self = [super init])) return nil;
    NSRect r = NSMakeRect(0, 0, 960, 640);
    _window = [[HexShotEditorWindow alloc] initWithContentRect:r styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskResizable) backing:NSBackingStoreBuffered defer:NO];
    _window.opaque = NO; _window.backgroundColor = [NSColor clearColor]; _window.hasShadow = YES;
    _window.minSize = NSMakeSize(SE_MIN_W, 380); _window.releasedWhenClosed = NO; _window.delegate = self;
    _window.animationBehavior = NSWindowAnimationBehaviorDocumentWindow;
    _editorView = [[HexShotEditorView alloc] initWithFrame:r]; _editorView->_st.hasWindow = YES;
    _editorView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable; _editorView.delegate = self;
    _window.contentView = _editorView; return self;
}
- (NSData *)exportDataJPEG:(BOOL)isJPEG tiff:(NSData **)outTIFF {
    HexShotEditorView *v = self.editorView;
    return se_export_flattened(v->_image, v->_st.shotScale, v.marks, v->_st.dim, v->_st.hasCrop, v->_st.crop, isJPEG, outTIFF);
}
- (void)editorDidRequestCopy {
    [self.editorView commitInlineInput:YES]; NSData *tiff = nil, *png = [self exportDataJPEG:NO tiff:&tiff]; if (!png) return;
    NSPasteboard *pb = [NSPasteboard generalPasteboard]; [pb clearContents];
    [pb declareTypes:(tiff ? @[NSPasteboardTypePNG, NSPasteboardTypeTIFF] : @[NSPasteboardTypePNG]) owner:nil];
    [pb setData:png forType:NSPasteboardTypePNG]; if (tiff) [pb setData:tiff forType:NSPasteboardTypeTIFF];
    [self.editorView flash:YES];
}
- (BOOL)saveToPath:(NSString *)path {
    if (!path.length) return NO;
    NSString *ext = path.pathExtension.lowercaseString;
    NSData *data = [self exportDataJPEG:([ext isEqualToString:@"jpg"] || [ext isEqualToString:@"jpeg"]) tiff:nil];
    return data && se_write_atomic_file(path.fileSystemRepresentation, (const uint8_t *)data.bytes, data.length);
}
- (void)editorDidRequestSave { [self.editorView commitInlineInput:YES]; if ([self saveToPath:self.filePath]) [self.editorView flash:NO]; else [self editorDidRequestSaveAs]; }
- (void)editorDidRequestSaveAs {
    [self.editorView commitInlineInput:YES];
    NSSavePanel *sp = [NSSavePanel savePanel]; sp.allowedContentTypes = @[ UTTypePNG, UTTypeJPEG ];
    sp.nameFieldStringValue = self.filePath.lastPathComponent ?: @"screenshot.png";
    uint64_t gen = self.activeGen; __weak HexShotEditorController *ws = self;
    [sp beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse r) {
        HexShotEditorController *ss = ws; if (!ss || ss.activeGen != gen || se_gen_now() != gen) return;
        if (r == NSModalResponseOK && sp.URL.fileURL && [ss saveToPath:sp.URL.path]) { ss.filePath = sp.URL.path; ss.window.title = sp.URL.lastPathComponent; }
    }];
}
- (void)editorDidRequestPin {
    [self.editorView commitInlineInput:YES];
    NSString *tmp = [NSTemporaryDirectory() stringByAppendingPathComponent:[NSString stringWithFormat:@"hex-pin-%@.png", NSUUID.UUID.UUIDString]];
    NSData *png = [self exportDataJPEG:NO tiff:nil];
    if (!png || !se_write_atomic_file(tmp.fileSystemRepresentation, (const uint8_t *)png.bytes, png.length)) return;
    typedef uint64_t (*SePinFn)(const uint8_t *, uint64_t);
    SePinFn fn = (SePinFn)dlsym(RTLD_DEFAULT, "hex_mac_pin_open");
    if (fn) { const char *fs = tmp.fileSystemRepresentation; fn((const uint8_t *)fs, (uint64_t)strlen(fs)); }
}
- (void)editorDidRequestClose { [self.window close]; }
- (void)editorDidRequestReveal { if (self.filePath.length) [[NSWorkspace sharedWorkspace] activateFileViewerSelectingURLs:@[[NSURL fileURLWithPath:self.filePath]]]; }
- (void)installKeyMonitor {
    [self removeKeyMonitor]; __weak HexShotEditorController *ws = self;
    self.keyMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown handler:^NSEvent *(NSEvent *e) {
        HexShotEditorController *ss = ws; if (!ss || e.window != ss.window || [ss.window.firstResponder isKindOfClass:[NSTextView class]]) return e;
        NSEventModifierFlags m = e.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagShift | NSEventModifierFlagOption | NSEventModifierFlagControl);
        NSString *ch = e.charactersIgnoringModifiers.lowercaseString;
        if (m == (NSEventModifierFlagCommand | NSEventModifierFlagShift)) {
            if ([ch isEqualToString:@"z"]) { [ss.editorView redoAction]; return nil; }
            if ([ch isEqualToString:@"s"]) { [ss editorDidRequestSaveAs]; return nil; }
            if ([ch isEqualToString:@"="] || [ch isEqualToString:@"+"]) { [ss.editorView zoomBy:1.25 reset:NO]; return nil; }
        }
        if (m == NSEventModifierFlagCommand) {
            if ([ch isEqualToString:@"z"]) { [ss.editorView undoAction]; return nil; }
            if ([ch isEqualToString:@"s"]) { [ss editorDidRequestSave]; return nil; }
            if ([ch isEqualToString:@"c"]) { [ss editorDidRequestCopy]; return nil; }
            if ([ch isEqualToString:@"w"]) { [ss.window close]; return nil; }
            if ([ch isEqualToString:@"="] || [ch isEqualToString:@"+"]) { [ss.editorView zoomBy:1.25 reset:NO]; return nil; }
            if ([ch isEqualToString:@"-"]) { [ss.editorView zoomBy:0.8 reset:NO]; return nil; }
            if ([ch isEqualToString:@"0"]) { [ss.editorView zoomBy:1.0 reset:YES]; return nil; }
            return e;
        }
        if (m != 0 && m != NSEventModifierFlagShift) return e;
        if (e.keyCode == 53) { if (![ss.editorView handleEscape]) [ss.window close]; return nil; }
        if ((e.keyCode == 36 || e.keyCode == 76) && [ss.editorView handleReturn]) return nil;
        if (e.keyCode == 51 || e.keyCode == 117) { [ss.editorView deleteSelected]; return nil; }
        if (ch.length == 1) { unichar uc = [ch characterAtIndex:0]; if (uc >= 'a' && uc <= 'z') { const char *p = strchr("vplarhsbtc", (int)uc); if (p) { [ss.editorView pickTool:(SeTool)(p - "vplarhsbtc")]; return nil; } } }
        return e;
    }];
}
- (void)removeKeyMonitor { if (self.keyMonitor) { [NSEvent removeMonitor:self.keyMonitor]; self.keyMonitor = nil; } }
- (void)presentImage:(CGImageRef)img path:(NSString *)path gen:(uint64_t)gen {
    if (se_gen_now() != gen) { CGImageRelease(img); return; }
    if (self.window.attachedSheet) [self.window endSheet:self.window.attachedSheet];
    self.activeGen = gen; self.filePath = path; self.window.title = path.lastPathComponent ?: @"Screenshot";
    [self.editorView setCGImage:img scale:(NSScreen.mainScreen ? NSScreen.mainScreen.backingScaleFactor : 2.0)];
    CGImageRelease(img); [self.editorView pickTool:SE_TOOL_ARROW]; [self installKeyMonitor];
    if (!self.window.isVisible) [self.window center];
    [self.window makeKeyAndOrderFront:nil]; [NSApp activate];
}
- (void)closeEditor {
    if (self.window.attachedSheet) [self.window endSheet:self.window.attachedSheet];
    [self removeKeyMonitor]; [self.editorView setCGImage:NULL scale:1.0]; self.filePath = nil;
    if (self.window.isVisible) [self.window orderOut:nil];
}
- (void)windowWillClose:(NSNotification *)n { (void)n; uint64_t g = self.activeGen; [self removeKeyMonitor]; [self.editorView setCGImage:NULL scale:1.0]; self.filePath = nil; se_set_open_if_gen(g, 0); }
@end

// ---- Exported C ABI (must match hex_host.h & parity_host_tests.m) ----
uint64_t hex_mac_shot_editor_open(const uint8_t *path, uint64_t path_len) {
    if (!path || path_len == 0 || path_len >= SE_PATH_MAX || memchr(path, '\0', (size_t)path_len) != NULL) return 0;
    char copy[SE_PATH_MAX]; memcpy(copy, path, (size_t)path_len); copy[path_len] = '\0';
    CGImageRef img = NULL; NSString *nsPath = nil;
    @autoreleasepool {
        img = se_load_cgimage(copy);
        if (img) nsPath = [[NSString alloc] initWithBytes:copy length:(NSUInteger)path_len encoding:NSUTF8StringEncoding];
    }
    if (!img || !nsPath) { if (img) CGImageRelease(img); return 0; }
    pthread_mutex_lock(&g_se_lock); uint64_t gen = ++g_se_gen; g_se_open = 1; pthread_mutex_unlock(&g_se_lock);
    void (^blk)(void) = ^{ @autoreleasepool { if (se_gen_now() != gen) { CGImageRelease(img); return; } if (!g_se_ctrl) g_se_ctrl = [[HexShotEditorController alloc] init]; [g_se_ctrl presentImage:img path:nsPath gen:gen]; } };
    if ([NSThread isMainThread]) blk(); else dispatch_async(dispatch_get_main_queue(), blk);
    return 1;
}
uint64_t hex_mac_shot_editor_is_open(void) { pthread_mutex_lock(&g_se_lock); uint64_t v = (uint64_t)g_se_open; pthread_mutex_unlock(&g_se_lock); return v; }
void hex_mac_shot_editor_close(void) {
    pthread_mutex_lock(&g_se_lock); uint64_t gen = ++g_se_gen; g_se_open = 0; pthread_mutex_unlock(&g_se_lock);
    void (^blk)(void) = ^{ @autoreleasepool { if (se_gen_now() == gen && g_se_ctrl) [g_se_ctrl closeEditor]; } };
    if ([NSThread isMainThread]) blk(); else dispatch_async(dispatch_get_main_queue(), blk);
}
uint64_t hex_mac_system_is_dark(void) {
    @autoreleasepool {
        NSString *style = [[NSUserDefaults standardUserDefaults] stringForKey:@"AppleInterfaceStyle"];
        if (style && [style caseInsensitiveCompare:@"Dark"] == NSOrderedSame) return 1;
        return 0;
    }
}
uint64_t hex_mac_system_has_backdrop(void) { return 0; }

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_shot_editor(NSString *scene, BOOL dark) {
    NSString *sc = scene ?: @"styles";
    CGFloat sw = 960.0, sh = 640.0; int iw = 1200, ih = 800;
    if ([sc isEqualToString:@"styles"]) { sw = 1360.0; sh = 900.0; ih = 1000; }
    else if ([sc isEqualToString:@"narrow"]) { sw = 600.0; sh = 640.0; }
    else if ([sc isEqualToString:@"send"]) { iw = 1440; ih = 900; }
    HexShotEditorView *v = [[HexShotEditorView alloc] initWithFrame:NSMakeRect(0, 0, sw, sh)];
    v->_forceDarkSet = YES; v->_forceDark = dark; v->_st.snapshotMode = YES; v->_st.hasWindow = NO;
    v.appearance = [NSAppearance appearanceNamed:(dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua)];
    v.layer.contentsScale = 2.0; v.layer.opaque = YES;
    CGImageRef img = se_snap_mock_shot(iw, ih); [v setCGImage:img scale:2.0]; if (img) CGImageRelease(img);
    NSString *cd = @"", *sq = @""; NSArray<SeSendRow *> *rows = nil;
    se_snap_populate(sc, &v->_st, v.marks, &cd, &sq, &rows);
    v.commentDraft = cd; v.sendQuery = sq; v.sendFixtureRows = rows;
    v.needsDisplay = YES; return v;
}
#endif