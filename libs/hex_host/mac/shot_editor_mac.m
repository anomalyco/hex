// Native macOS Screenshot Editor v4 (view, controller, event queue, C-ABI).
// C-ABI: hex_mac_shot_editor_{open,is_open,close,set_config,poll,set_sessions,set_send_state},
//        hex_mac_system_{is_dark,has_backdrop}.
#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import "hex_host.h"
#import "shot_editor_glass.h"
#import "shot_editor_text.h"
#import "shot_editor_input.h"
#include <dlfcn.h>
#include <pthread.h>

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_shot_editor(NSString *scene, BOOL dark);
#endif

@interface SeQueuedEvent : NSObject
@property (nonatomic) uint64_t action;
@property (nonatomic, strong) NSData *payload;
@end
@implementation SeQueuedEvent @end

static const NSUInteger SE_EVT_QUEUE_CAP = 32;
static pthread_mutex_t g_se_lock = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_se_gen = 0, g_se_cfg_flags = SE_CFG_CONFIRM_DELETE;
static int g_se_open = 0;
static NSMutableArray<SeQueuedEvent *> *g_se_events = nil;

static void se_wake_ui(void) {
#ifndef HEX_PARITY_SNAPSHOT
    hex_mac_wake_ui();
#endif
}
static void se_enqueue_event(uint64_t action, NSString *payload) {
    SeQueuedEvent *ev = [[SeQueuedEvent alloc] init];
    ev.action = action;
    ev.payload = payload.length ? [payload dataUsingEncoding:NSUTF8StringEncoding] : nil;
    pthread_mutex_lock(&g_se_lock);
    if (!g_se_events) g_se_events = [NSMutableArray array];
    while (g_se_events.count >= SE_EVT_QUEUE_CAP) [g_se_events removeObjectAtIndex:0];
    [g_se_events addObject:ev];
    pthread_mutex_unlock(&g_se_lock);
    se_wake_ui();
}
static void se_set_open_if_gen(uint64_t gen, int val) {
    BOOL wake = NO;
    pthread_mutex_lock(&g_se_lock);
    if (g_se_gen == gen && g_se_open != val) { g_se_open = val; wake = YES; }
    pthread_mutex_unlock(&g_se_lock);
    if (wake) se_wake_ui();
}
static uint64_t se_gen_now(void) { pthread_mutex_lock(&g_se_lock); uint64_t g = g_se_gen; pthread_mutex_unlock(&g_se_lock); return g; }
static uint64_t se_cfg_now(void) { pthread_mutex_lock(&g_se_lock); uint64_t f = g_se_cfg_flags; pthread_mutex_unlock(&g_se_lock); return f; }
static void se_apply_cfg_flags(SeState *st, uint64_t flags) {
    st->copyCloses = (flags & SE_CFG_COPY_CLOSES) != 0;
    st->confirmDelete = (flags & SE_CFG_CONFIRM_DELETE) != 0;
    st->narrateAvailable = (flags & SE_CFG_NARRATE_AVAIL) != 0;
}
static bool se_write_atomic_file(const char *path, const uint8_t *data, size_t len) {
    if (!path || !path[0] || !data || len == 0) return false;
#ifndef HEX_PARITY_SNAPSHOT
    return hex_mac_write_file_atomic((const uint8_t *)path, (uint64_t)strlen(path), data, (uint64_t)len, 128u * 1024u * 1024u, 1) != 0;
#else
    NSString *p = [NSString stringWithUTF8String:path];
    return p && [[NSData dataWithBytesNoCopy:(void *)data length:len freeWhenDone:NO] writeToFile:p atomically:YES];
#endif
}

@interface HexShotEditorView : NSView <NSTextFieldDelegate, NSTextViewDelegate, HexSeInputHost> {
@public
    SeState _st;
    SeHitList _hits;
    SeDragState _drag;
    CGRect _triggers[SE_PK_COUNT], _sliderTrack, _inputR, _popupScrollR, _sidebarScrollR;
    SeLayout _layout;
    BOOL _forceDarkSet, _forceDark;
    CGImageRef _image;
}
@property (nonatomic, weak) id<HexShotEditorDelegate> delegate;
@property (nonatomic, strong) NSMutableArray<SeMark *> *marks;
@property (nonatomic, strong) NSMutableArray<SeUndoEntry *> *undoStack, *redoStack;
@property (nonatomic, strong) SeMark *draftMark;
@property (nonatomic, strong) SeRedactCache *redactCache;
@property (nonatomic, copy) NSString *commentDraft, *sendQuery, *sendMsg;
@property (nonatomic, strong) NSArray<SeSendRow *> *sendRows;
@property (nonatomic) BOOL hasSendFixtureRows;
@property (nonatomic, strong) NSTextField *inlineField;
@property (nonatomic, strong) HexSeTextView *textView;
@property (nonatomic, strong) HexSePanes *glass;
@property (nonatomic, strong) CALayer *toolPill;
@property (nonatomic, strong) NSTrackingArea *trackArea;
@property (nonatomic, strong) NSArray<NSValue *> *dragStartPts;
@end

@implementation HexShotEditorView
- (instancetype)initWithFrame:(NSRect)frame {
    if (!(self = [super initWithFrame:frame])) return nil;
    self.wantsLayer = YES;
    _marks = [NSMutableArray array]; _undoStack = [NSMutableArray array]; _redoStack = [NSMutableArray array];
    _redactCache = [[SeRedactCache alloc] init];
    _commentDraft = @""; _sendQuery = @""; _sendMsg = @"";
    memset(&_st, 0, sizeof(_st)); memset(&_drag, 0, sizeof(_drag));
    _st.tool = SE_TOOL_ARROW; _st.dim = 40; _st.zoomMode = SE_ZOOM_FIT; _st.zoom = 1.0; _st.shotScale = 2.0;
    _st.selectedIdx = -1; _st.commentMarkIdx = -1; _st.editingTextIdx = -1;
    se_apply_cfg_flags(&_st, se_cfg_now());
    for (int i = 0; i < SE_TOOL_COUNT; i++) _st.toolStyles[i] = se_style_default();
    _st.toolStyles[SE_TOOL_HIGHLIGHT] = se_style_highlight();
    _st.toolStyles[SE_TOOL_TEXT] = se_style_text();
    [self registerForDraggedTypes:@[NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardTypeTIFF]];
    return self;
}
- (void)dealloc { if (_image) CGImageRelease(_image); }
- (BOOL)isFlipped { return YES; }
- (SeState *)seState { return &_st; }
- (SeLayout *)seLayout { return &_layout; }
- (SeHitList *)seHits { return &_hits; }
- (SeDragState *)seDrag { return &_drag; }
- (void)markDirty { self.needsDisplay = YES; }
- (BOOL)isDarkEffective {
    if (_forceDarkSet) return _forceDark;
    return [[self.effectiveAppearance bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]] isEqualToString:NSAppearanceNameDarkAqua];
}
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_st.snapshotMode) return;
    if (self.trackArea) [self removeTrackingArea:self.trackArea];
    NSTrackingAreaOptions opts = NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect;
    self.trackArea = [[NSTrackingArea alloc] initWithRect:self.bounds options:opts owner:self userInfo:nil];
    [self addTrackingArea:self.trackArea];
}
- (void)setCGImage:(CGImageRef)img scale:(CGFloat)scale {
    [self commitInlineInput:NO];
    if (_image) { CGImageRelease(_image); _image = NULL; }
    if (img) _image = CGImageRetain(img);
    [_redactCache clear];
    [_marks removeAllObjects]; [_undoStack removeAllObjects]; [_redoStack removeAllObjects];
    _draftMark = nil; _st.hasCrop = NO; _st.crop = CGRectZero;
    _st.zoomMode = SE_ZOOM_FIT; _st.zoom = 1.0; _st.pan = CGPointZero;
    _st.selectedIdx = -1; _st.popup = SE_POPUP_NONE; _st.commentMarkIdx = -1;
    _st.popupScrollY = 0.0; _st.sidebarScrollY = 0.0; _st.shotScale = se_clamp_dpi_scale(scale);
    _st.canUndo = NO; _st.canRedo = NO; _st.copiedFlash = NO; _st.savedFlash = NO;
    _st.pinned = NO; _st.spaceHeld = NO; _st.dropHover = NO;
    _st.sendStatus = SE_SEND_IDLE; _sendMsg = @""; _sendQuery = @""; _sendRows = nil; _hasSendFixtureRows = NO;
    _st.renderGen++; self.needsDisplay = YES;
}
- (CGSize)shotPx { return _image ? CGSizeMake((CGFloat)CGImageGetWidth(_image), (CGFloat)CGImageGetHeight(_image)) : CGSizeMake(1, 1); }
- (void)syncHistoryFlags { _st.canUndo = (_undoStack.count > 0); _st.canRedo = (_redoStack.count > 0); }
- (SeUndoEntry *)captureUndo {
    SeUndoEntry *e = [[SeUndoEntry alloc] init];
    NSMutableArray *cp = [NSMutableArray arrayWithCapacity:_marks.count];
    for (SeMark *m in _marks) [cp addObject:[m copy]];
    e.marks = cp; e.hasCrop = _st.hasCrop; e.crop = _st.crop; e.dim = _st.dim; e.selectedIdx = _st.selectedIdx;
    return e;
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
    _st.popup = SE_POPUP_NONE; _st.renderGen++;
    [self syncHistoryFlags]; [self removeInlineControls]; [self recomputeAndClampPan];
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
- (void)recomputeAndClampPan {
    CGSize sp = [self shotPx];
    _layout = se_compute_layout(&_st, _marks, self.bounds.size, sp);
    CGPoint clamped = se_clamp_pan(_st.pan, _layout.stage.size, _layout.image.size);
    if (fabs(clamped.x - _st.pan.x) > 0.01 || fabs(clamped.y - _st.pan.y) > 0.01) {
        _st.pan = clamped; _layout = se_compute_layout(&_st, _marks, self.bounds.size, sp);
    }
    [self syncInlineFrames]; self.needsDisplay = YES;
}
- (void)setZoomMode:(SeZoomMode)mode zoom:(CGFloat)zoom {
    _st.zoomMode = mode;
    if (mode == SE_ZOOM_FIT) { _st.zoom = 1.0; _st.pan = CGPointZero; }
    else _st.zoom = fmin(fmax(zoom, SE_ZOOM_MIN), SE_ZOOM_MAX);
    [self recomputeAndClampPan];
}
- (void)zoomBy:(CGFloat)factor { se_zoom_around_point(&_st, &_layout, factor, CGPointZero, NO); [self recomputeAndClampPan]; }
- (void)setSidebarOpen:(BOOL)open { if (_st.sidebarOpen != open) { _st.sidebarOpen = open; [self recomputeAndClampPan]; } }
- (void)togglePopup:(SePopupKind)kind {
    if (_st.popup == kind) { _st.popup = SE_POPUP_NONE; _st.popupScrollY = 0.0; self.needsDisplay = YES; return; }
    [self commitInlineInput:YES]; _st.popup = kind; _st.popupScrollY = 0.0; self.needsDisplay = YES;
}
- (void)pickTool:(SeTool)tool {
    [self commitInlineInput:YES]; _st.popup = SE_POPUP_NONE; _st.popupScrollY = 0.0;
    if (tool != SE_TOOL_SELECT) _st.selectedIdx = -1;
    _st.tool = tool; [self recomputeAndClampPan];
}
- (void)deleteSelected {
    if (_st.selectedIdx < 0 || (NSUInteger)_st.selectedIdx >= _marks.count) return;
    [self pushUndo]; [_marks removeObjectAtIndex:(NSUInteger)_st.selectedIdx]; _st.selectedIdx = -1;
    if (_st.popup == SE_POPUP_COMMENT) { _st.popup = SE_POPUP_NONE; [self removeInlineControls]; }
    _st.renderGen++; self.needsDisplay = YES;
}
- (void)clearAll {
    if (!_marks.count && !_st.hasCrop) return;
    [self commitInlineInput:NO]; [self pushUndo]; [_marks removeAllObjects];
    _st.hasCrop = NO; _st.crop = CGRectZero; _st.selectedIdx = -1; _st.popup = SE_POPUP_NONE;
    _st.renderGen++; [self recomputeAndClampPan];
}
- (void)flash:(BOOL)copied {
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
    if (_st.isTyping) { _st.typingStyle = ns; [self syncInlineFrames]; self.needsDisplay = YES; return; }
    if (_st.selectedIdx >= 0 && (NSUInteger)_st.selectedIdx < _marks.count && !_marks[(NSUInteger)_st.selectedIdx].isImage) {
        if (pu) [self pushUndo];
        _marks[(NSUInteger)_st.selectedIdx].style = ns; _st.renderGen++;
    } else _st.toolStyles[_st.tool] = ns;
    self.needsDisplay = YES;
}
- (void)addImageLayer:(NSImage *)img atShotCenter:(CGPoint)centerPx {
    if (!img || !_image || (NSInteger)_marks.count >= SE_MAX_MARKS) return;
    [self commitInlineInput:YES];
    CGRect r = se_image_drop_rect(img, centerPx, [self shotPx], _st.shotScale);
    [self pushUndo]; [_marks addObject:[SeMark imageMark:img rect:r]];
    _st.selectedIdx = (NSInteger)_marks.count - 1; _st.tool = SE_TOOL_SELECT; _st.renderGen++; self.needsDisplay = YES;
}
- (BOOL)pasteImageFromPasteboard {
    NSImage *img = se_image_from_pasteboard(NSPasteboard.generalPasteboard); if (!img) return NO;
    CGRect vp = CGRectIsEmpty(_layout.viewport) ? CGRectMake(0, 0, [self shotPx].width, [self shotPx].height) : _layout.viewport;
    [self addImageLayer:img atShotCenter:CGPointMake(CGRectGetMidX(vp), CGRectGetMidY(vp))];
    return YES;
}

// ---- Inline text (below glass) & popup fields (above glass) ----
- (void)removeInlineControls {
    if (self.inlineField) { self.inlineField.delegate = nil; [self.inlineField removeFromSuperview]; self.inlineField = nil; }
    if (self.textView) { self.textView.delegate = nil; self.textView.onCommit = nil; self.textView.onEscape = nil; [self.textView removeFromSuperview]; self.textView = nil; }
}
- (void)syncInlineFrames {
    if (self.textView && _st.isTyping) se_text_sync_canvas_view(self.textView, &_st, &_layout);
    else if (self.inlineField && (_st.popup == SE_POPUP_COMMENT || _st.popup == SE_POPUP_SEND) && !CGRectIsEmpty(_inputR))
        self.inlineField.frame = se_text_inline_frame(_inputR);
}
- (void)beginTextAt:(CGPoint)shotPt editIndex:(NSInteger)idx {
    [self commitInlineInput:YES];
    NSString *init = se_text_begin_state(&_st, _marks, shotPt, idx);
    _layout = se_compute_layout(&_st, _marks, self.bounds.size, [self shotPx]);
    __weak HexShotEditorView *ws = self;
    self.textView = se_text_mount_canvas(self, self.glass, init, &_st, &_layout, self, idx >= 0, ^{ [ws commitInlineInput:YES]; });
    self.needsDisplay = YES;
}
- (void)openCommentFor:(NSInteger)idx {
    if (idx < 0 || (NSUInteger)idx >= _marks.count) return;
    SeMark *m = _marks[(NSUInteger)idx]; if (m.isImage || m.tool != SE_TOOL_ARROW || !m.points.count) return;
    [self commitInlineInput:YES];
    _st.popup = SE_POPUP_COMMENT; _st.commentMarkIdx = idx; _st.selectedIdx = idx; _st.popupScrollY = 0.0;
    self.commentDraft = m.comment ?: @""; [self plan]; [self removeInlineControls];
    self.inlineField = se_text_mount_field(self, self.glass, self.commentDraft, @"Add a comment…", _inputR, [self isDarkEffective], _st.snapshotMode, self, YES);
    self.needsDisplay = YES;
}
- (void)openSendPopover {
    if (_st.popup == SE_POPUP_SEND) { [self commitInlineInput:NO]; return; }
    [self commitInlineInput:YES];
    _st.popup = SE_POPUP_SEND; _st.sendSelected = 0; _st.popupScrollY = 0.0; self.sendQuery = @""; self.sendMsg = @"";
    if (!_st.snapshotMode && !self.hasSendFixtureRows) { _st.sendStatus = SE_SEND_LOADING; se_enqueue_event(SE_EVT_REQUEST_SESSIONS, @""); }
    [self plan]; [self removeInlineControls];
    self.inlineField = se_text_mount_field(self, self.glass, @"", @"Search sessions…", _inputR, [self isDarkEffective], _st.snapshotMode, self, NO);
    self.needsDisplay = YES;
}
- (void)clearCommentAndCommit { self.commentDraft = @""; if (self.inlineField) self.inlineField.stringValue = @""; [self commitInlineInput:YES]; }
- (void)commitInlineInput:(BOOL)save {
    if (_st.isTyping) se_text_commit_typing(&_st, _marks, self.textView ? self.textView.string : @"", [self shotPx], save, ^{ [self pushUndo]; });
    else if (_st.popup == SE_POPUP_COMMENT) {
        se_text_commit_comment(&_st, _marks, self.inlineField ? self.inlineField.stringValue : self.commentDraft, save, ^{ [self pushUndo]; });
        self.commentDraft = @"";
    } else if (_st.popup == SE_POPUP_SEND) { _st.popup = SE_POPUP_NONE; self.sendQuery = @""; }
    else _st.popup = SE_POPUP_NONE;
    [self removeInlineControls]; self.needsDisplay = YES;
}
- (BOOL)textView:(NSTextView *)tv shouldChangeTextInRange:(NSRange)r replacementString:(NSString *)rep {
    return tv == self.textView ? se_text_allow_change(tv, r, rep) : YES;
}
- (void)textDidChange:(NSNotification *)n {
    if (n.object == self.textView && _st.isTyping) { se_text_sync_canvas_view(self.textView, &_st, &_layout); self.needsDisplay = YES; }
}
- (void)controlTextDidChange:(NSNotification *)n {
    if (n.object != self.inlineField) return;
    if (_st.popup == SE_POPUP_COMMENT) self.commentDraft = self.inlineField.stringValue;
    else if (_st.popup == SE_POPUP_SEND) { self.sendQuery = self.inlineField.stringValue; _st.sendSelected = 0; _st.popupScrollY = 0.0; }
    self.needsDisplay = YES;
}
- (BOOL)control:(NSControl *)c textView:(NSTextView *)tv doCommandBySelector:(SEL)sel {
    (void)c; (void)tv;
    return se_text_handle_field_cmd(&_st, _sendRows, _sendQuery, sel,
        ^(NSInteger i){ [self executeSendRow:i]; }, ^(BOOL s){ [self commitInlineInput:s]; }, ^{ self.needsDisplay = YES; });
}
- (void)executeSendRow:(NSInteger)idx {
    NSArray<SeSendRow *> *rows = se_filter_send_rows(_sendRows, _sendQuery);
    if (idx < 0 || (NSUInteger)idx >= rows.count) return;
    SeSendRow *row = rows[(NSUInteger)idx];
    if (row.actionId == SE_SEND_ACT_SESSION) { [self.delegate editorDidRequestSendToSession:row.sessionId]; return; }
    [self commitInlineInput:NO];
    if (row.actionId == SE_SEND_ACT_COPY) [self.delegate editorDidRequestCopy];
    else if (row.actionId == SE_SEND_ACT_SAVE_AS) [self.delegate editorDidRequestSaveAs];
    else if (row.actionId == SE_SEND_ACT_PIN) [self.delegate editorDidRequestPin];
    else if (row.actionId == SE_SEND_ACT_REVEAL) [self.delegate editorDidRequestReveal];
}

// ---- Drawing & 15 glass panes ----
- (NSArray<SeSendRow *> *)filteredSend { return _st.popup == SE_POPUP_SEND ? se_filter_send_rows(_sendRows, _sendQuery) : nil; }
- (void)drawSidebarIn:(CGContextRef)ctx drawBg:(BOOL)drawBg {
    BOOL plan = (ctx == NULL); CGRect sr = CGRectZero; CGFloat maxY = 0.0;
    se_draw_sidebar(ctx, &_layout, &_st, _marks, plan ? &_hits : NULL, &sr, &maxY, drawBg);
    if (plan) { _sidebarScrollR = sr; _st.sidebarMaxScrollY = maxY; }
}
- (void)drawPopupsIn:(CGContextRef)ctx drawBg:(BOOL)drawBg {
    BOOL plan = (ctx == NULL); CGRect sr = CGRectZero, ir = CGRectZero; CGFloat maxY = 0.0;
    se_draw_popups(ctx, &_layout, &_st, _marks, _triggers, [self filteredSend],
                   self.sendQuery, self.sendMsg, self.commentDraft, plan ? &_hits : NULL, &sr, &maxY, &ir, drawBg);
    if (plan) { _popupScrollR = sr; _st.popupMaxScrollY = maxY; _inputR = ir; }
}
- (void)plan {
    _st.dark = [self isDarkEffective]; _hits.count = 0;
    _sliderTrack = CGRectZero; _inputR = CGRectZero; _popupScrollR = CGRectZero; _sidebarScrollR = CGRectZero;
    _st.popupMaxScrollY = 0.0; _st.sidebarMaxScrollY = 0.0; memset(_triggers, 0, sizeof(_triggers));
    _layout = se_compute_layout(&_st, _marks, self.bounds.size, [self shotPx]);
    se_draw_comment_pins(NULL, &_st, _marks, _layout, &_hits);
    for (int i = 0; i < SE_PLATE_COUNT; i++) {
        if (i == SE_PLATE_SIDEBAR) [self drawSidebarIn:NULL drawBg:NO];
        else se_draw_plate(NULL, i, &_st, _marks, _layout, &_hits, _triggers, &_sliderTrack);
    }
    se_draw_copy(NULL, &_st, _layout, &_hits);
    [self drawPopupsIn:NULL drawBg:NO];
}
- (void)viewWillDraw {
    [super viewWillDraw]; [self plan]; [self syncInlineFrames];
    if (_st.snapshotMode) return;
    if (!self.glass || self.glass->dark != _st.dark) {
        [self.glass removeFromSuperview];
        __weak HexShotEditorView *ws = self;
        self.glass = [[HexSePanes alloc] initWithFrame:self.bounds dark:_st.dark count:SE_GLASS_COUNT specs:SE_GLASS behind:NO paint:^(CGContextRef ctx, int which) {
            HexShotEditorView *ss = ws; if (!ss) return;
            if (which == SE_POPOVER) [ss drawPopupsIn:ctx drawBg:NO];
            else if (which == SE_PLATE_SIDEBAR) [ss drawSidebarIn:ctx drawBg:NO];
            else se_draw_plate(ctx, which, &ss->_st, ss.marks, ss->_layout, NULL, NULL, NULL);
        }];
        if (self.inlineField) [self addSubview:self.glass positioned:NSWindowBelow relativeTo:self.inlineField];
        else [self addSubview:self.glass];
        self.toolPill = se_tool_pill(self.glass);
    }
    for (int i = 0; i < SE_PLATE_COUNT; i++) [self.glass place:i at:se_plate_at(_layout, i) radius:se_plate_radius(i) kind:0];
    CGRect pop = _st.popup != SE_POPUP_NONE ? se_popup_rect(&_layout, &_st, _marks, _triggers, [self filteredSend], self.commentDraft) : CGRectZero;
    [self.glass place:SE_POPOVER at:pop radius:16.0 kind:(_st.popup == SE_POPUP_PICKER ? 100 + (NSInteger)_st.openPicker : (NSInteger)_st.popup)];
    se_slide_pill(self.toolPill, _st.tool);
    if (_drag.kind == SE_DRAG_NONE || _drag.kind == SE_DRAG_SLIDER) [self.glass redraw];
}
- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext; if (!ctx) return;
    BOOL flat = _st.snapshotMode; if (flat) [self plan];
    SePal pal = se_palette(_st.dark);
    CGContextSaveGState(ctx);
    CGContextSetAllowsAntialiasing(ctx, true); CGContextSetShouldAntialias(ctx, true); CGContextSetAllowsFontSmoothing(ctx, false);
    if (flat) hg_draw_sheet(ctx, _layout.panel, SE_PANEL_RADIUS, _st.dark);
    CGContextSaveGState(ctx);
    hg_clip(ctx, _layout.panel, SE_PANEL_RADIUS);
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
        CGContextSaveGState(ctx); CGContextScaleCTM(ctx, _layout.fit, _layout.fit);
        se_draw_marks_live(ctx, _image, _layout.shotPx, _marks, _draftMark,
                           _st.isTyping ? _st.editingTextIdx : -1, _st.dim, _layout.scale, _st.renderGen, _redactCache);
        CGContextRestoreGState(ctx);
        se_draw_selection(ctx, &_st, _marks, _layout.fit, _layout.scale);
        CGContextRestoreGState(ctx);
    }
    CGContextRestoreGState(ctx);
    hg_stroke(ctx, ir, SE_INNER_RADIUS, 0.5, hg_ink(_st.dark, 0.16));
    se_draw_crop_overlay(ctx, &_st, _layout);
    se_draw_comment_pins(ctx, &_st, _marks, _layout, NULL);
    if (_st.dropHover) hg_stroke(ctx, CGRectInset(_layout.panel, 6.0, 6.0), fmax(SE_PANEL_RADIUS - 6.0, 8.0), 2.0, [[NSColor controlAccentColor] colorWithAlphaComponent:0.85]);
    CGContextRestoreGState(ctx);
    hg_stroke(ctx, _layout.panel, SE_PANEL_RADIUS, 0.5, se_nscolor(pal.edge));
    for (int i = 0; flat && i < SE_PLATE_COUNT; i++) {
        CGRect r = se_plate_at(_layout, i); if (CGRectIsEmpty(r)) continue;
        if (i == SE_PLATE_SIDEBAR) { [self drawSidebarIn:ctx drawBg:YES]; continue; }
        CGFloat rad = se_plate_radius(i);
        hg_fill(ctx, r, rad, se_nscolor(pal.plate)); hg_stroke(ctx, r, rad, 0.5, se_nscolor(pal.edge));
        se_draw_plate(ctx, i, &_st, _marks, _layout, NULL, NULL, NULL);
    }
    se_draw_copy(ctx, &_st, _layout, NULL);
    if (flat) [self drawPopupsIn:ctx drawBg:YES];
    CGContextRestoreGState(ctx);
}

// ---- Pointer, scroll, pinch & drag/drop ----
- (void)updateSliderAt:(CGPoint)vp {
    if (_sliderTrack.size.width <= 1.0) return;
    BOOL isDim = NO; uint8_t val = se_slider_value_at(&_st, _marks, _sliderTrack, vp, &isDim);
    if (isDim) { _st.dim = val; _st.renderGen++; self.needsDisplay = YES; }
    else { SeStyle s = se_active_style(&_st, _marks); s.strength = val; [self applyStyle:s pushUndo:NO]; }
}
- (void)beginSliderDragAt:(CGPoint)vp { [self pushUndo]; _drag.kind = SE_DRAG_SLIDER; [self updateSliderAt:vp]; }
- (void)refreshCursorAt:(CGPoint)vp {
    BOOL ptr = NO; int tag = se_hit_test(&_hits, vp, &ptr);
    if (tag != _st.hoverTag) { _st.hoverTag = tag; self.needsDisplay = YES; }
    [se_cursor_for_point(&_st, &_layout, &_hits, vp, _drag.kind, ptr) set];
}
- (void)refreshCursorNow { if (self.window) [self refreshCursorAt:[self convertPoint:self.window.mouseLocationOutsideOfEventStream fromView:nil]]; }
- (void)mouseDown:(NSEvent *)ev { se_handle_mouse_down(self, [self convertPoint:ev.locationInWindow fromView:nil], ev); }
- (void)mouseDragged:(NSEvent *)ev { se_handle_mouse_dragged(self, [self convertPoint:ev.locationInWindow fromView:nil], ev); }
- (void)mouseUp:(NSEvent *)ev { se_handle_mouse_up(self, [self convertPoint:ev.locationInWindow fromView:nil]); }
- (void)mouseMoved:(NSEvent *)ev { [self refreshCursorAt:[self convertPoint:ev.locationInWindow fromView:nil]]; }
- (void)mouseExited:(NSEvent *)ev { (void)ev; if (_st.hoverTag != SE_HIT_NONE) { _st.hoverTag = SE_HIT_NONE; self.needsDisplay = YES; } }
- (void)scrollWheel:(NSEvent *)ev {
    BOOL clamp = NO;
    if (se_handle_scroll_wheel(&_st, &_layout, _popupScrollR, _sidebarScrollR, [self convertPoint:ev.locationInWindow fromView:nil], ev, &clamp)) {
        if (clamp) [self recomputeAndClampPan]; else self.needsDisplay = YES;
    }
}
- (void)magnifyWithEvent:(NSEvent *)ev {
    se_zoom_around_point(&_st, &_layout, fmax(1.0 + ev.magnification, 0.1), [self convertPoint:ev.locationInWindow fromView:nil], YES);
    [self recomputeAndClampPan];
}
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)sender {
    if (_image && se_pasteboard_has_image(sender.draggingPasteboard)) { _st.dropHover = YES; self.needsDisplay = YES; return NSDragOperationCopy; }
    return NSDragOperationNone;
}
- (void)draggingExited:(id<NSDraggingInfo>)sender { (void)sender; if (_st.dropHover) { _st.dropHover = NO; self.needsDisplay = YES; } }
- (BOOL)performDragOperation:(id<NSDraggingInfo>)sender {
    _st.dropHover = NO; self.needsDisplay = YES;
    NSImage *img = se_image_from_pasteboard(sender.draggingPasteboard); if (!img || !_image) return NO;
    [self addImageLayer:img atShotCenter:se_shot_point_from_view(&_layout, [self convertPoint:sender.draggingLocation fromView:nil])];
    return YES;
}
- (void)setFrameSize:(NSSize)sz { [super setFrameSize:sz]; [self recomputeAndClampPan]; }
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

static void se_register_window_defaults(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        [[NSUserDefaults standardUserDefaults] registerDefaults:@{@"NSScreenLayoutAdjustOnWindowMove": @NO}];
    });
}
static HexShotEditorWindow *se_make_window(NSRect r, id<NSWindowDelegate> delegate) {
    HexShotEditorWindow *w = [[HexShotEditorWindow alloc] initWithContentRect:r styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskResizable) backing:NSBackingStoreBuffered defer:NO];
    w.opaque = NO; w.backgroundColor = [NSColor clearColor]; w.hasShadow = YES;
    w.minSize = NSMakeSize(SE_MIN_W, 380); w.releasedWhenClosed = NO; w.delegate = delegate;
    w.animationBehavior = NSWindowAnimationBehaviorDocumentWindow;
    return w;
}

@implementation HexShotEditorController
- (instancetype)init {
    if (!(self = [super init])) return nil;
    se_register_window_defaults();
    NSRect r = NSMakeRect(0, 0, 960, 640);
    _window = se_make_window(r, self);
    _editorView = [[HexShotEditorView alloc] initWithFrame:r]; _editorView->_st.hasWindow = YES;
    _editorView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable; _editorView.delegate = self;
    _window.contentView = _editorView; return self;
}
- (void)ensureFreshWindowIfHidden {
    if (self.window.isVisible || self.activeGen == 0) return;
    // Drop the previous NSWindow so a reopened screenshot never inherits its cached per-display frames.
    self.window.delegate = nil;
    self.window.contentView = nil;
    self.window = se_make_window(self.editorView.frame, self);
    self.window.contentView = self.editorView;
}
- (NSData *)exportDataJPEG:(BOOL)isJPEG tiff:(NSData **)outTIFF {
    HexShotEditorView *v = self.editorView;
    return se_export_flattened(v->_image, v->_st.shotScale, v.marks, v->_st.dim, v->_st.hasCrop, v->_st.crop, isJPEG, outTIFF);
}
- (void)editorDidRequestCopy {
    [self.editorView commitInlineInput:YES];
    NSData *tiff = nil, *png = [self exportDataJPEG:NO tiff:&tiff]; if (!png) return;
    NSPasteboard *pb = [NSPasteboard generalPasteboard]; [pb clearContents];
    [pb declareTypes:(tiff ? @[NSPasteboardTypePNG, NSPasteboardTypeTIFF] : @[NSPasteboardTypePNG]) owner:nil];
    [pb setData:png forType:NSPasteboardTypePNG]; if (tiff) [pb setData:tiff forType:NSPasteboardTypeTIFF];
    [self.editorView flash:YES]; se_enqueue_event(SE_EVT_COPIED, self.filePath ?: @"");
    if (self.editorView->_st.copyCloses) {
        uint64_t gen = self.activeGen; __weak HexShotEditorController *ws = self;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.25 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
            HexShotEditorController *ss = ws;
            if (ss && ss.activeGen == gen && se_gen_now() == gen && ss.window.isVisible) [ss.window close];
        });
    }
}
- (BOOL)saveToPath:(NSString *)path {
    if (!path.length) return NO;
    NSString *ext = path.pathExtension.lowercaseString;
    NSData *data = [self exportDataJPEG:([ext isEqualToString:@"jpg"] || [ext isEqualToString:@"jpeg"]) tiff:nil];
    return data && se_write_atomic_file(path.fileSystemRepresentation, (const uint8_t *)data.bytes, data.length);
}
- (void)editorDidRequestSave {
    [self.editorView commitInlineInput:YES];
    if ([self saveToPath:self.filePath]) { [self.editorView flash:NO]; se_enqueue_event(SE_EVT_SAVED, self.filePath); }
    else [self editorDidRequestSaveAs];
}
- (void)editorDidRequestSaveAs {
    [self.editorView commitInlineInput:YES];
    NSSavePanel *sp = [NSSavePanel savePanel]; sp.allowedContentTypes = @[UTTypePNG, UTTypeJPEG];
    sp.nameFieldStringValue = self.filePath.lastPathComponent ?: @"screenshot.png";
    uint64_t gen = self.activeGen; __weak HexShotEditorController *ws = self;
    [sp beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse r) {
        HexShotEditorController *ss = ws; if (!ss || ss.activeGen != gen || se_gen_now() != gen) return;
        if (r == NSModalResponseOK && sp.URL.fileURL && [ss saveToPath:sp.URL.path]) {
            ss.filePath = sp.URL.path; ss.editorView->_st.hasFile = YES;
            ss.window.title = sp.URL.lastPathComponent; [ss.editorView flash:NO];
            se_enqueue_event(SE_EVT_SAVED, ss.filePath);
        }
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
    self.editorView->_st.pinned = YES; self.editorView.needsDisplay = YES;
}
- (void)editorDidRequestTrash {
    if (!self.editorView->_st.hasFile || !self.filePath.length) return;
    [self.editorView commitInlineInput:YES];
    NSString *path = [self.filePath copy];
    if (!self.editorView->_st.confirmDelete) { se_enqueue_event(SE_EVT_DELETE_FILE, path); return; }
    NSAlert *al = [[NSAlert alloc] init];
    al.messageText = @"Move this file to Trash?"; al.informativeText = @"You can restore it from the Trash.";
    NSButton *del = [al addButtonWithTitle:@"Move to Trash"]; del.hasDestructiveAction = YES;
    [al addButtonWithTitle:@"Cancel"];
    uint64_t gen = self.activeGen; __weak HexShotEditorController *ws = self;
    [al beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse r) {
        HexShotEditorController *ss = ws; if (!ss || ss.activeGen != gen || se_gen_now() != gen) return;
        if (r == NSAlertFirstButtonReturn) se_enqueue_event(SE_EVT_DELETE_FILE, path);
    }];
}
- (void)editorDidRequestNarrate {
    [self.editorView commitInlineInput:YES];
    NSString *payload = se_narrate_payload(self.editorView, &self.editorView->_layout);
    if (payload.length) se_enqueue_event(SE_EVT_NARRATE, payload);
}
- (void)editorDidRequestSendToSession:(NSString *)sessionId {
    if (!sessionId.length) return;
    NSString *tmp = [NSTemporaryDirectory() stringByAppendingPathComponent:[NSString stringWithFormat:@"hex-send-%@.png", NSUUID.UUID.UUIDString]];
    NSData *png = [self exportDataJPEG:NO tiff:nil];
    if (!png || !se_write_atomic_file(tmp.fileSystemRepresentation, (const uint8_t *)png.bytes, png.length)) {
        self.editorView->_st.sendStatus = SE_SEND_FAILED; self.editorView.sendMsg = @"Could not export image.";
        self.editorView.needsDisplay = YES; return;
    }
    NSString *summary = se_text_comments_summary(self.editorView.marks);
    self.editorView->_st.sendStatus = SE_SEND_SENDING; self.editorView.sendMsg = @""; self.editorView.needsDisplay = YES;
    se_enqueue_event(SE_EVT_SEND_SESSION, [NSString stringWithFormat:@"%@\t%@\t%@", sessionId, tmp, summary]);
}
- (void)editorDidRequestClose { [self.window close]; }
- (void)editorDidRequestReveal { if (self.filePath.length) [[NSWorkspace sharedWorkspace] activateFileViewerSelectingURLs:@[[NSURL fileURLWithPath:self.filePath]]]; }
- (void)installKeyMonitor {
    [self removeKeyMonitor]; __weak HexShotEditorController *ws = self;
    self.keyMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:(NSEventMaskKeyDown | NSEventMaskKeyUp) handler:^NSEvent *(NSEvent *e) {
        HexShotEditorController *ss = ws;
        return ss ? se_handle_key_event(e, ss.window, ss.editorView) : e;
    }];
}
- (void)removeKeyMonitor { if (self.keyMonitor) { [NSEvent removeMonitor:self.keyMonitor]; self.keyMonitor = nil; } }
static NSScreen *se_screen_for_cursor(void) {
    NSPoint pt = [NSEvent mouseLocation];
    for (NSScreen *s in NSScreen.screens) {
        if (NSMouseInRect(pt, s.frame, NO)) return s;
    }
    return NSScreen.mainScreen ?: NSScreen.screens.firstObject;
}

- (void)presentImage:(CGImageRef)img dpiScale:(CGFloat)dpiScale path:(NSString *)path gen:(uint64_t)gen {
    if (se_gen_now() != gen) { CGImageRelease(img); return; }
    if (self.window.attachedSheet) [self.window endSheet:self.window.attachedSheet];
    [self ensureFreshWindowIfHidden];
    self.activeGen = gen; self.filePath = path; self.window.title = path.lastPathComponent ?: @"Screenshot";
    NSScreen *scr = se_screen_for_cursor();
    CGFloat sc = dpiScale > 0.0 ? se_clamp_dpi_scale(dpiScale) : se_clamp_dpi_scale(scr ? scr.backingScaleFactor : 2.0);
    [self.editorView setCGImage:img scale:sc]; CGImageRelease(img);
    self.editorView->_st.hasFile = (path.length > 0); self.editorView->_st.sidebarOpen = NO;
    se_apply_cfg_flags(&self.editorView->_st, se_cfg_now());
    [self.editorView pickTool:SE_TOOL_ARROW]; [self installKeyMonitor];
    CGRect vf = scr ? scr.visibleFrame : CGRectMake(0.0, 0.0, 1440.0, 900.0);
    self.window.minSize = NSMakeSize(fmin(SE_MIN_W, vf.size.width), fmin(SE_MIN_H, vf.size.height));
    BOOL reduced = hg_reduce_motion();
    self.window.animationBehavior = reduced ? NSWindowAnimationBehaviorNone : NSWindowAnimationBehaviorDocumentWindow;
    CGRect target = se_initial_window_frame([self.editorView shotPx], sc, vf);
    [self.window setFrame:target display:YES animate:(self.window.isVisible && !reduced)];
    [self.window makeKeyAndOrderFront:nil]; [NSApp activate];
}
- (void)closeEditor {
    if (self.window.attachedSheet) [self.window endSheet:self.window.attachedSheet];
    [self removeKeyMonitor]; [self.editorView setCGImage:NULL scale:1.0]; self.filePath = nil;
    if (self.window.isVisible) [self.window orderOut:nil];
}
- (void)windowDidResignKey:(NSNotification *)n {
    (void)n; self.editorView->_st.spaceHeld = NO;
    if (self.editorView->_drag.kind == SE_DRAG_PAN) self.editorView->_drag.kind = SE_DRAG_NONE;
}
- (void)windowWillClose:(NSNotification *)n {
    (void)n; uint64_t g = self.activeGen; NSString *p = self.filePath ?: @"";
    [self removeKeyMonitor]; [self.editorView setCGImage:NULL scale:1.0]; self.filePath = nil;
    se_set_open_if_gen(g, 0); se_enqueue_event(SE_EVT_CLOSED, p);
}
@end

// ---- Exported C ABI (must match hex_host.h & parity_host_tests.m) ----
uint64_t hex_mac_shot_editor_open(const uint8_t *path, uint64_t path_len) {
    if (!path || path_len == 0 || path_len >= SE_PATH_MAX || memchr(path, '\0', (size_t)path_len) != NULL) return 0;
    char copy[SE_PATH_MAX]; memcpy(copy, path, (size_t)path_len); copy[path_len] = '\0';
    CGImageRef img = NULL; CGFloat dpiScale = 0.0; NSString *nsPath = nil;
    @autoreleasepool {
        img = se_load_cgimage_ex(copy, &dpiScale);
        if (img) nsPath = [[NSString alloc] initWithBytes:copy length:(NSUInteger)path_len encoding:NSUTF8StringEncoding];
    }
    if (!img || !nsPath) { if (img) CGImageRelease(img); return 0; }
    pthread_mutex_lock(&g_se_lock); uint64_t gen = ++g_se_gen; g_se_open = 1; pthread_mutex_unlock(&g_se_lock);
    void (^blk)(void) = ^{ @autoreleasepool {
        if (se_gen_now() != gen) { CGImageRelease(img); return; }
        if (!g_se_ctrl) g_se_ctrl = [[HexShotEditorController alloc] init];
        [g_se_ctrl presentImage:img dpiScale:dpiScale path:nsPath gen:gen];
    } };
    if ([NSThread isMainThread]) blk(); else dispatch_async(dispatch_get_main_queue(), blk);
    return 1;
}
uint64_t hex_mac_shot_editor_is_open(void) { pthread_mutex_lock(&g_se_lock); uint64_t v = (uint64_t)g_se_open; pthread_mutex_unlock(&g_se_lock); return v; }
void hex_mac_shot_editor_close(void) {
    pthread_mutex_lock(&g_se_lock); uint64_t gen = ++g_se_gen; g_se_open = 0; pthread_mutex_unlock(&g_se_lock);
    void (^blk)(void) = ^{ @autoreleasepool { if (se_gen_now() == gen && g_se_ctrl) [g_se_ctrl closeEditor]; } };
    if ([NSThread isMainThread]) blk(); else dispatch_async(dispatch_get_main_queue(), blk);
}
uint64_t hex_mac_shot_editor_set_config(uint64_t flags) {
    pthread_mutex_lock(&g_se_lock); g_se_cfg_flags = flags; int open = g_se_open; pthread_mutex_unlock(&g_se_lock);
    if (open) {
        void (^blk)(void) = ^{ @autoreleasepool { if (g_se_ctrl) { se_apply_cfg_flags(&g_se_ctrl.editorView->_st, flags); g_se_ctrl.editorView.needsDisplay = YES; } } };
        if ([NSThread isMainThread]) blk(); else dispatch_async(dispatch_get_main_queue(), blk);
    }
    return 1;
}
uint64_t hex_mac_shot_editor_poll(uint64_t *out_action, uint64_t action_cap, uint8_t *out_payload, uint64_t out_cap) {
    uint64_t act = SE_EVT_NONE; NSData *bytes = nil;
    pthread_mutex_lock(&g_se_lock);
    if (g_se_events.count > 0) { SeQueuedEvent *ev = g_se_events[0]; [g_se_events removeObjectAtIndex:0]; act = ev.action; bytes = ev.payload; }
    pthread_mutex_unlock(&g_se_lock);
    if (out_action && action_cap > 0) out_action[0] = act;
    if (act == SE_EVT_NONE || !bytes.length || !out_payload || out_cap == 0) return 0;
    size_t n = bytes.length < (size_t)out_cap ? bytes.length : (size_t)out_cap;
    memcpy(out_payload, bytes.bytes, n);
    return (uint64_t)n;
}
uint64_t hex_mac_shot_editor_set_sessions(uint64_t status, const uint8_t *tsv, uint64_t tsv_len) {
    NSArray<SeSendRow *> *rows = nil;
    @autoreleasepool { rows = se_parse_sessions_tsv(tsv, tsv_len); }
    void (^blk)(void) = ^{ @autoreleasepool {
        if (!g_se_ctrl) return;
        HexShotEditorView *v = g_se_ctrl.editorView;
        v.sendRows = rows; v.hasSendFixtureRows = NO; v->_st.sendStatus = (SeSendStatus)status; v->_st.sendSelected = 0; v.needsDisplay = YES;
    } };
    if ([NSThread isMainThread]) blk(); else dispatch_async(dispatch_get_main_queue(), blk);
    return 1;
}
uint64_t hex_mac_shot_editor_set_send_state(uint64_t status, const uint8_t *msg, uint64_t msg_len) {
    NSString *s = (msg && msg_len > 0) ? [[NSString alloc] initWithBytes:msg length:(NSUInteger)msg_len encoding:NSUTF8StringEncoding] : @"";
    void (^blk)(void) = ^{ @autoreleasepool {
        if (!g_se_ctrl) return;
        HexShotEditorView *v = g_se_ctrl.editorView;
        v->_st.sendStatus = (SeSendStatus)status; v.sendMsg = s ?: @""; v.needsDisplay = YES;
    } };
    if ([NSThread isMainThread]) blk(); else dispatch_async(dispatch_get_main_queue(), blk);
    return 1;
}
uint64_t hex_mac_system_is_dark(void) {
    @autoreleasepool {
        NSString *style = [[NSUserDefaults standardUserDefaults] stringForKey:@"AppleInterfaceStyle"];
        return (style && [style caseInsensitiveCompare:@"Dark"] == NSOrderedSame) ? 1 : 0;
    }
}
uint64_t hex_mac_system_has_backdrop(void) { return 0; }
uint64_t hex_mac_system_reduce_motion(void) { return hg_reduce_motion() ? 1 : 0; }

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_shot_editor(NSString *scene, BOOL dark) {
    NSString *sc = scene ?: @"styles"; CGSize viewSz = CGSizeMake(960.0, 640.0);
    CGImageRef img = NULL; NSArray<SeSendRow *> *rows = nil; NSString *cd = @"", *sm = @"";
    HexShotEditorView *v = [[HexShotEditorView alloc] initWithFrame:NSMakeRect(0, 0, viewSz.width, viewSz.height)];
    v->_forceDarkSet = YES; v->_forceDark = dark; v->_st.snapshotMode = YES; v->_st.hasWindow = NO; v->_st.dark = dark;
    v.appearance = [NSAppearance appearanceNamed:(dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua)];
    v.layer.contentsScale = 2.0; v.layer.opaque = YES;
    se_snap_populate(sc, dark, &v->_st, v.marks, &rows, &viewSz, &img, &cd, &sm);
    if (img) { if (v->_image) CGImageRelease(v->_image); v->_image = img; }
    v->_st.snapshotMode = YES; v->_st.hasWindow = NO; v->_st.dark = dark;
    if (v->_st.shotScale <= 0.0) v->_st.shotScale = 2.0;
    v->_st.renderGen++;
    v.commentDraft = cd ?: @""; v.sendMsg = sm ?: @""; v.sendRows = rows; v.hasSendFixtureRows = (rows != nil);
    v.frame = NSMakeRect(0, 0, viewSz.width, viewSz.height); v.needsDisplay = YES;
    return v;
}
#endif
