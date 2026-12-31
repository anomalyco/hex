// Native macOS Capture History window v4: view, window controller, C-ABI, and snapshot scenes.
// The seven exported C-ABI entry points are declared in hex_host.h.
#import <AppKit/AppKit.h>
#import "hex_host.h"
#import "capture_history_input.h"

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_capture_history(NSString *scene, BOOL dark);
#endif

@interface HexChField : NSTextField
@property (nonatomic, copy) void (^onFocus)(void);
@end
@implementation HexChField
- (BOOL)becomeFirstResponder { BOOL ok = [super becomeFirstResponder]; if (ok && self.onFocus) self.onFocus(); return ok; }
@end
@interface HexChClip : NSView
@end
@implementation HexChClip
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)p { NSView *h = [super hitTest:p]; return h == self ? nil : h; }
@end
@implementation HexChCanvas
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)p { (void)p; return nil; }
- (void)drawRect:(NSRect)r { (void)r; CGContextRef c = NSGraphicsContext.currentContext.CGContext; if (c && self.paint) self.paint(c); }
@end

static BOOL ch_is_dark(HexChView *v) {
    if (v->snap) return v->dark;
    int t = ch_theme(v->cfg);
    if (t == 1 || t == 2) return t == 1;
    NSAppearance *a = v.window.effectiveAppearance ?: NSApp.effectiveAppearance ?: v.effectiveAppearance;
    return [[a bestMatchFromAppearancesWithNames:@[ NSAppearanceNameDarkAqua, NSAppearanceNameAqua ]] isEqualToString:NSAppearanceNameDarkAqua];
}
static void ch_measure_lights(HexChView *v) {
    NSButton *z = [v.window standardWindowButton:NSWindowZoomButton];
    if (!z) return;
    BOOL full = v.window.styleMask & NSWindowStyleMaskFullScreen;
    CGRect r = [v convertRect:z.bounds fromView:z];
    if (full) { v->trafficRight = 0; v->trafficY = 29; return; }
    if (CGRectGetMaxX(r) > 40 && CGRectGetMidY(r) > 8 && CGRectGetMidY(r) < 40) { v->trafficRight = CGRectGetMaxX(r); v->trafficY = fmax(26, round(CGRectGetMidY(r))); }
}
static void ch_plan(HexChView *v) {
    if (!v->stale) return;
    v->stale = NO; v->dark = ch_is_dark(v);
    ch_measure_lights(v);
    for (int pass = 0; pass < 2; pass++) {
        v->replan = NO; v->nhits = 0;
        ch_frame(v);
        if (!v->expanded) ch_grid(v);
        ch_paint(v, NULL, CH_ONLY_ALL);
        if (!v->replan) break;
    }
}
static void ch_dirty(HexChView *v) {
    v->stale = YES;
    v.needsDisplay = YES;
    v->scrim.needsDisplay = YES;
}
static void ch_tint_editor(HexChView *v, NSText *e) {
    if (![e isKindOfClass:NSTextView.class]) return;
    NSTextView *t = (NSTextView *)e;
    t.insertionPointColor = ch_ink(v, HG_INK);
    t.selectedTextAttributes = @{ NSBackgroundColorAttributeName: ch_ink(v, 0.22) };
}
static void ch_focus(HexChView *v, NSTextField *f) {
    if (!f || f.hidden || !v.window || f.currentEditor) return;
    [v.window makeFirstResponder:f];
    ch_tint_editor(v, f.currentEditor);
    f.currentEditor.selectedRange = NSMakeRange(f.stringValue.length, 0);
}
static void ch_unfocus(HexChView *v) {
    NSResponder *r = v.window.firstResponder;
    if (r && r != v) [v.window makeFirstResponder:v];
    if (v->searchFocus) { v->searchFocus = NO; ch_dirty(v); }
}

// ---- Timers: one runs only while something counts down or moves ----
static BOOL ch_tick(HexChView *v) {
    double now = ch_now(v);
    BOOL live = NO;
    for (int i = 0; i < 4; i++) {
        double *end = i == 0 ? &v->toastEnd : i == 1 ? &v->copiedEnd : i == 2 ? &v->ocrCopiedEnd : &v->undoEnd;
        if (*end <= 0) continue;
        if (*end > now) { live = YES; continue; }
        *end = 0;
        if (i == 1) v->copiedId = nil;
        if (i == 2) v->ocrCopiedId = nil;
        ch_dirty(v);
    }
    if (v->jumpStart > 0) {
        double t = hg_unit((now - v->jumpStart) / 0.38);
        v->scroll[CH_SC_GRID] = v->jumpFrom + (v->jumpTo - v->jumpFrom) * (1 - pow(1 - t, 3));
        if (t >= 1) v->jumpStart = 0;
        else live = YES;
        v->scrolledAt = now; ch_dirty(v);
    }
    if (v->scrolledAt > 0) {
        if (now - v->scrolledAt > 1.0) { v->scrolledAt = 0; v.needsDisplay = YES; }
        else live = YES;
    }
    if (v->undoEnd > now) [v->glassTop redraw];
    return live;
}
static void ch_arm_timer(HexChView *v) {
    if (v->timer || v->snap || !v.window) return;
    __weak HexChView *wv = v;
    v->timer = [NSTimer timerWithTimeInterval:1.0 / 60 repeats:YES block:^(NSTimer *t) {
        HexChView *s = wv;
        if (s && ch_tick(s)) return;
        [t invalidate];
        if (s) s->timer = nil;
    }];
    [NSRunLoop.mainRunLoop addTimer:v->timer forMode:NSRunLoopCommonModes];
}

// ---- Live subviews around the glass ----
static HexChField *ch_make_field(HexChView *v, NSString *label) {
    HexChField *f = [[HexChField alloc] initWithFrame:NSMakeRect(0, 0, 100, 17)];
    f.bordered = NO; f.bezeled = NO; f.drawsBackground = NO; f.focusRingType = NSFocusRingTypeNone;
    f.font = [NSFont systemFontOfSize:12.5]; f.cell.wraps = NO; f.cell.scrollable = YES; f.cell.usesSingleLineMode = YES;
    f.delegate = v; f.accessibilityLabel = label; f.hidden = YES;
    return f;
}
static void ch_place_field(HexChView *v, NSTextField *f, CGRect r, NSString *ph) {
    f.hidden = CGRectIsEmpty(r);
    if (f.hidden) return;
    r = ch_R(r.origin.x, floor(r.origin.y), r.size.width, 17);
    if (!NSEqualRects(f.frame, r)) f.frame = r;
    NSColor *ink = ch_ink(v, HG_INK);
    if (![f.textColor isEqual:ink]) f.textColor = ink;
    NSString *key = [NSString stringWithFormat:@"%d%@", v->dark, ph];
    if ([f.identifier isEqualToString:key]) return;
    f.identifier = key;
    f.placeholderAttributedString = [[NSAttributedString alloc] initWithString:ph attributes:@{ NSFontAttributeName: f.font, NSForegroundColorAttributeName: ch_ink(v, CH_MUTED) }];
}
static HexChPanes *ch_glass(HexChView *v, int from, int n) {
    HgPaneSpec spec[CH_P_COUNT];
    for (int i = 0; i < n; i++) spec[i] = (HgPaneSpec){ HG_FROSTED, ch_is_sheet_pane(from + i) || from + i >= CH_P_UNDO ? HG_TINT_SHEET : HG_TINT_PILL * 0.6 };
    __weak HexChView *wv = v;
    return [[HexChPanes alloc] initWithFrame:v.bounds dark:v->dark count:n specs:spec behind:NO paint:^(CGContextRef c, int which) {
        HexChView *s = wv;
        if (!s) return;
        CGContextSetAllowsFontSmoothing(c, false);
        ch_plan(s);
        ch_paint(s, c, from + which);
    }];
}
static void ch_sync_text(HexChView *v, ChItem *it, BOOL show) {
    NSView *box = v->liveClip;
    box.hidden = !show;
    if (!show) return;
    CGRect r = v->L.liveText, vis = v->L.liveClip;
    box.frame = vis;
    NSTextView *t = v->textScroll.documentView;
    NSString *key = [NSString stringWithFormat:@"%@|%d|%g|%@|%lu", it->ident, v->dark, r.size.width, v->query, (unsigned long)it->ocr.hash];
    v->textScroll.frame = CGRectOffset(CGRectInset(r, 0, -2), -vis.origin.x, -vis.origin.y);
    if ([key isEqualToString:v->liveKey]) return;
    BOOL fresh = ![v->liveKey hasPrefix:[it->ident stringByAppendingString:@"|"]];
    v->liveKey = key;
    NSAttributedString *a = ch_ocr_attr(v, it, !v->expanded);
    t.frame = ch_R(0, 0, r.size.width, r.size.height);
    t.minSize = NSMakeSize(r.size.width, r.size.height);
    [t.textStorage setAttributedString:a];
    ch_tint_editor(v, t);
    [t sizeToFit];
    if (fresh) { [t setSelectedRange:NSMakeRange(0, 0)]; [t scrollPoint:NSZeroPoint]; }
}
static void ch_sync_video(HexChView *v, BOOL above) {
    ChPlayer *p = v->player;
    if (!p->clip) return;
    BOOL show = !CGRectIsEmpty(v->L.media) && !CGRectIsEmpty(v->L.mediaClip) && (p->playing || p->pos > 0); // the poster shows until then
    NSUInteger at = [v.subviews indexOfObjectIdenticalTo:p->clip], g = [v.subviews indexOfObjectIdenticalTo:v->glass];
    if (at == NSNotFound || (at > g) != above) [v addSubview:p->clip positioned:above ? NSWindowAbove : NSWindowBelow relativeTo:v->glass];
    p->clip.hidden = !show;
    if (!show) return;
    CGRect m = v->L.media, c = v->L.mediaClip;
    p->clip.frame = c;
    p->host.frame = ch_R(m.origin.x - c.origin.x, CGRectGetMaxY(c) - CGRectGetMaxY(m), m.size.width, m.size.height);
    hg_quiet(^{ p->host.layer.cornerRadius = above ? 10 : 8; p->layer.frame = p->host.bounds; });
}
static void ch_sync(HexChView *v) {
    ch_bind_player(v);
    ch_plan(v);
    if (v->snap || !v->field) return;
    if (!v->glass || v->glass->dark != v->dark) {
        [v->glass removeFromSuperview]; [v->glassTop removeFromSuperview];
        v->glass = ch_glass(v, 0, CH_P_UNDO); v->glassTop = ch_glass(v, CH_P_UNDO, CH_P_COUNT - CH_P_UNDO);
        [v addSubview:v->glass positioned:NSWindowBelow relativeTo:v->liveClip];
        [v addSubview:v->glassTop positioned:NSWindowAbove relativeTo:v->scrim];
    }
    for (int i = 0; i < CH_P_COUNT; i++) {
        NSInteger kind = i == CH_P_SHEET ? v->sheet : i == CH_P_UNDO || i == CH_P_TOAST ? 1 : 0;
        [(i < CH_P_UNDO ? v->glass : v->glassTop) place:i < CH_P_UNDO ? i : i - CH_P_UNDO at:v->L.plates[i] radius:v->L.pr[i] kind:kind];
    }
    [v->glass redraw]; [v->glassTop redraw];
    v->scrim.hidden = !v->sheet || v->sheet == CH_SHEET_SEND;
    NSUInteger at = [v.subviews indexOfObjectIdenticalTo:v->liveClip], g = [v.subviews indexOfObjectIdenticalTo:v->glass];
    if ((at < g) != (BOOL)v->expanded) [v addSubview:v->liveClip positioned:v->expanded ? NSWindowBelow : NSWindowAbove relativeTo:v->glass];
    ChItem *it = ch_sel(v);
    ch_sync_text(v, it, it && it->kind == CH_OCR && !CGRectIsEmpty(v->L.liveClip));
    ch_sync_video(v, !v->expanded);
    ch_place_field(v, v->field, v->L.field, ch_placeholder(v));
    ch_place_field(v, v->sendField, v->L.sendField, @"Search OpenCode sessions…");
}
static void ch_teardown(HexChView *v) {
    [v->timer invalidate]; v->timer = nil;
    ch_player_stop(v->player); v->player->onTick = nil;
    ch_media_clear(v->media); v->media->onLoad = nil;
    v->onClose = nil; v->onTheme = nil;
    [((NSTextView *)v->textScroll.documentView) setString:@""];
}

static NSString *ch_chars(NSEvent *e) { return e.charactersIgnoringModifiers.lowercaseString ?: @""; }
static BOOL ch_typing(HexChView *v, NSString *k) {
    NSResponder *r = v.window.firstResponder;
    if (![r isKindOfClass:NSTextView.class]) return NO;
    NSTextView *t = (NSTextView *)r;
    return t.isEditable || ([k isEqualToString:@"c"] && t.selectedRange.length > 0);
}

@implementation HexChView
- (instancetype)initWithFrame:(NSRect)f {
    if (!(self = [super initWithFrame:f])) return nil;
    self.wantsLayer = YES;
    self.layerContentsRedrawPolicy = NSViewLayerContentsRedrawDuringViewResize;
    cfg = g_ch_cfg; items = list = @[]; days = @[]; terms = @[]; sessions = @[]; query = @""; sendQuery = @""; sendMsg = @"";
    tileBuf = [NSMutableData dataWithLength:sizeof(CGRect)];
    selIdx = -1; stale = YES; railOn = YES; trafficRight = 79; trafficY = 26;
    __weak HexChView *wv = self;
    media = ch_media_new(^{ HexChView *s = wv; if (s) ch_dirty(s); });
    player = ch_player_new();
    player->onTick = ^{
        HexChView *s = wv;
        if (!s) return;
        [s->glass redraw]; // only the transport moves
        if (s->player->clip.hidden) ch_dirty(s);
    };
    return self;
}
- (void)installLiveViews {
    liveClip = [[HexChClip alloc] initWithFrame:NSZeroRect]; liveClip.wantsLayer = YES; liveClip.layer.masksToBounds = YES;
    textScroll = [NSTextView scrollableTextView];
    textScroll.drawsBackground = NO; textScroll.autohidesScrollers = YES; textScroll.scrollerStyle = NSScrollerStyleOverlay;
    NSTextView *t = textScroll.documentView;
    t.editable = NO; t.selectable = YES; t.drawsBackground = NO; t.delegate = self;
    t.textContainer.lineFragmentPadding = 0; t.textContainerInset = NSMakeSize(0, 2);
    [liveClip addSubview:textScroll]; [self addSubview:liveClip];
    HexChField *f = ch_make_field(self, @"Search captures");
    __weak HexChView *wv = self;
    f.onFocus = ^{ HexChView *s = wv; if (s && !s->searchFocus) { s->searchFocus = YES; ch_dirty(s); } };
    field = f; [self addSubview:f];
    scrim = [[HexChCanvas alloc] initWithFrame:self.bounds];
    scrim.wantsLayer = YES; scrim.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    scrim.paint = ^(CGContextRef c) { HexChView *s = wv; if (s) ch_paint(s, c, CH_ONLY_SCRIM); };
    [self addSubview:scrim];
    sendField = ch_make_field(self, @"Search OpenCode sessions"); [self addSubview:sendField];
}
- (BOOL)isFlipped { return YES; }
- (BOOL)isOpaque { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)mouseDownCanMoveWindow { return NO; } // presses on bare background drag in mouseDown:
- (void)viewWillDraw { [super viewWillDraw]; if (!snap) ch_sync(self); }
- (void)drawRect:(NSRect)r {
    (void)r;
    CGContextRef c = NSGraphicsContext.currentContext.CGContext;
    if (!c) return;
    ch_plan(self);
    CGContextSaveGState(c); CGContextSetAllowsFontSmoothing(c, false);
    ch_paint(self, c, snap ? CH_ONLY_ALL : CH_ONLY_BASE);
    CGContextRestoreGState(c);
}
- (void)setFrameSize:(NSSize)s {
    [super setFrameSize:s];
    if (s.width >= 720) railForced = NO;
    hoverId = nil; ch_bind_player(self); ch_dirty(self);
}
- (void)viewDidChangeEffectiveAppearance { [super viewDidChangeEffectiveAppearance]; ch_dirty(self); if (onTheme) onTheme(); }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (snap || track) return;
    track = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited | NSTrackingActiveInKeyWindow | NSTrackingInVisibleRect owner:self userInfo:nil];
    [self addTrackingArea:track];
}
- (CGPoint)at:(NSEvent *)e { return [self convertPoint:e.locationInWindow fromView:nil]; }
- (void)mouseMoved:(NSEvent *)e { ch_move(self, [self at:e]); }
- (void)mouseExited:(NSEvent *)e { (void)e; ch_move(self, CGPointMake(-100, -100)); }
- (void)mouseDown:(NSEvent *)e {
    if (e.modifierFlags & NSEventModifierFlagControl) { [self rightMouseDown:e]; return; }
    if (ch_down(self, [self at:e], e.clickCount)) return;
    if (e.clickCount == 2 && [self at:e].y < 58) [self.window performZoom:nil];
    else [self.window performWindowDragWithEvent:e];
}
- (void)mouseDragged:(NSEvent *)e { if (drag) ch_slide(self, [self at:e].x, NO); else ch_move(self, [self at:e]); }
- (void)mouseUp:(NSEvent *)e { ch_up(self, [self at:e]); }
- (void)rightMouseDown:(NSEvent *)e {
    ch_plan(self);
    if (sheet) return;
    ChHit h = ch_hit_at(self, [self at:e]);
    NSInteger i = expanded ? (CGRectContainsPoint(L.media, [self at:e]) && (h.act == CH_A_NONE || h.arg == -1) ? selIdx : -1) : ch_tile_at(self, [self at:e]);
    if (i < 0) return;
    ChItem *it = list[i];
    if (L.insp) ch_select(self, i);
    hoverId2 = it->ident; ch_dirty(self);
    [NSMenu popUpContextMenu:ch_menu(self, it, @selector(chMenu:)) withEvent:e forView:self];
    hoverId2 = nil; ch_dirty(self);
}
- (void)chMenu:(NSMenuItem *)i {
    NSInteger k = ch_index(self, i.representedObject);
    if (k >= 0) ch_act(self, (ChHit){ CGRectZero, (int)i.tag, k });
}
- (void)scrollWheel:(NSEvent *)e {
    CGPoint p = [self at:e];
    if (ch_wheel(self, p, -e.scrollingDeltaY * (e.hasPreciseScrollingDeltas ? 1 : 12))) ch_move(self, p);
}
- (void)keyDown:(NSEvent *)e {
    BOOL chord = e.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagControl);
    if (!chord && !ch_key(self, e.keyCode, e.characters ?: @"")) [super keyDown:e];
}
- (void)cancelOperation:(id)s { (void)s; ch_escape(self); }
- (void)copy:(id)s { (void)s; ch_chord(self, @"c", NSEventModifierFlagCommand, NO); }
- (void)undo:(id)s { (void)s; ch_chord(self, @"z", NSEventModifierFlagCommand, NO); }
- (BOOL)textView:(NSTextView *)t doCommandBySelector:(SEL)sel {
    (void)t;
    if (sel == @selector(cancelOperation:)) { ch_unfocus(self); return ch_escape(self); }
    if (sel == @selector(moveLeft:) || sel == @selector(moveRight:)) return ch_key(self, sel == @selector(moveLeft:) ? 123 : 124, @"");
    return NO;
}
- (void)controlTextDidChange:(NSNotification *)n {
    if (n.object == field) { searchFocus = YES; ch_set_query(self, field.stringValue); }
    else { sendQuery = sendField.stringValue; sendSel = 0; scroll[CH_SC_SHEET] = 0; ch_dirty(self); }
}
- (void)controlTextDidBeginEditing:(NSNotification *)n { ch_tint_editor(self, n.userInfo[@"NSFieldEditor"]); }
- (void)controlTextDidEndEditing:(NSNotification *)n {
    if (n.object == field && searchFocus) { searchFocus = NO; ch_dirty(self); }
}
- (BOOL)control:(NSControl *)c textView:(NSTextView *)t doCommandBySelector:(SEL)sel {
    (void)t;
    if (c == field) {
        if (sel == @selector(cancelOperation:)) { if (query.length) ch_set_query(self, @""); ch_unfocus(self); return YES; }
        if (sel == @selector(insertNewline:) || sel == @selector(moveDown:)) { ch_unfocus(self); return YES; }
        return NO;
    }
    if (sel == @selector(cancelOperation:)) { ch_close_sheet(self); return YES; }
    NSInteger n = (NSInteger)ch_send_rows(self).count;
    if (sel == @selector(insertNewline:)) { if (n) ch_do(self, CH_A_SEND_ROW, sendSel); return YES; }
    if ((sel != @selector(moveDown:) && sel != @selector(moveUp:)) || !n) return NO;
    sendSel = (sendSel + (sel == @selector(moveDown:) ? 1 : n - 1)) % n;
    scroll[CH_SC_SHEET] = fmax(sendSel * 32.0 - 128, fmin(scroll[CH_SC_SHEET], sendSel * 32.0));
    ch_dirty(self);
    return YES;
}
@end

// ---- Window & controller ----
@interface HexChWindow : NSWindow
@end
@implementation HexChWindow
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)performKeyEquivalent:(NSEvent *)e {
    NSEventModifierFlags m = e.modifierFlags;
    if (e.type != NSEventTypeKeyDown || self.attachedSheet || !(m & NSEventModifierFlagCommand) || ![self.contentView isKindOfClass:HexChView.class])
        return [super performKeyEquivalent:e];
    HexChView *v = self.contentView;
    NSString *k = ch_chars(e);
    if (ch_chord(v, k, m, ch_typing(v, k))) return YES;
    if ([super performKeyEquivalent:e]) return YES;
    // A text field still edits when the app has no Edit menu.
    if ([v.window.firstResponder isKindOfClass:NSTextView.class]) {
        NSDictionary<NSString *, NSString *> *map = @{ @"c": @"copy:", @"v": @"paste:", @"x": @"cut:", @"a": @"selectAll:", @"z": @"undo:", @"Z": @"redo:" };
        SEL s = NSSelectorFromString(map[(m & NSEventModifierFlagShift) && [k isEqualToString:@"z"] ? @"Z" : k] ?: @"");
        if (s && [self.firstResponder tryToPerform:s with:self]) return YES;
        if (s && [NSApp sendAction:s to:nil from:self]) return YES;
    }
    return NO;
}
@end

@interface HexChController : NSObject <NSWindowDelegate> { @public NSWindow *win; HexChView *view; NSToolbar *bar; }
@end
static HexChController *g_ch_ctrl;

static void ch_finish(uint64_t gen) { // ends the session `gen`, once
    pthread_mutex_lock(&g_ch_lock);
    BOOL was = g_ch_gen == gen && g_ch_open;
    if (was) g_ch_open = 0;
    pthread_mutex_unlock(&g_ch_lock);
    if (was) ch_emit(CH_EVT_CLOSED, @"");
}
static inline void ch_theme_window(HexChController *k) {
    int t = ch_theme(k->view->cfg);
    k->win.appearance = t == 1 ? [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua] : t == 2 ? [NSAppearance appearanceNamed:NSAppearanceNameAqua] : nil;
    k->win.backgroundColor = ch_bg(ch_is_dark(k->view), 1);
}
static HexChView *ch_open_view(CGRect f, uint64_t gen) {
    HexChView *v = [[HexChView alloc] initWithFrame:f];
    v->openGen = gen;
    pthread_mutex_lock(&g_ch_lock);
    v->cfg = g_ch_cfg; NSArray *items = g_ch_items;
    pthread_mutex_unlock(&g_ch_lock);
    ch_default_panes(v);
    ch_set_items(v, items);
    return v;
}
static void ch_tear_down_ctrl(HexChController *k) {
    if (!k || !k->view) return;
    HexChView *v = k->view;
    k->view = nil;
    if (g_ch_ctrl == k) g_ch_ctrl = nil;
    k->win.delegate = nil;
    if (k->win.attachedSheet) [k->win endSheet:k->win.attachedSheet returnCode:NSModalResponseCancel];
    ch_teardown(v);
    k->win.contentView = nil;
}
@implementation HexChController
- (void)windowWillClose:(NSNotification *)n {
    (void)n;
    HexChController *keep = self;
    uint64_t gen = view ? view->openGen : 0;
    ch_tear_down_ctrl(keep);
    ch_finish(gen);
}
// An empty toolbar would hang over full screen.
- (void)windowWillEnterFullScreen:(NSNotification *)n { (void)n; win.toolbar = nil; }
- (void)windowDidExitFullScreen:(NSNotification *)n { (void)n; win.toolbar = bar; if (view) ch_dirty(view); }
- (void)windowDidFailToEnterFullScreen:(NSWindow *)w { (void)w; win.toolbar = bar; }
- (void)windowDidBecomeKey:(NSNotification *)n { (void)n; if (view) { view->hoverId = nil; ch_dirty(view); } }
- (void)windowDidResignKey:(NSNotification *)n { (void)n; if (view && !view->hoverId2) ch_move(view, CGPointMake(-100, -100)); }
@end

#ifndef HEX_PARITY_SNAPSHOT
static void ch_make_window(HexChController *k) {
    NSRect vf = (NSScreen.mainScreen ?: NSScreen.screens.firstObject).visibleFrame;
    if (NSIsEmptyRect(vf)) vf = NSMakeRect(0, 0, 1440, 900);
    NSRect r = NSMakeRect(0, 0, fmax(CH_MIN_W, fmin(CH_WIN_W, vf.size.width)), fmax(CH_MIN_H, fmin(CH_WIN_H, vf.size.height)));
    NSWindow *w = k->win = [[HexChWindow alloc] initWithContentRect:r
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable | NSWindowStyleMaskFullSizeContentView
        backing:NSBackingStoreBuffered defer:NO];
    w.title = @"Capture History";
    w.titlebarAppearsTransparent = YES; w.titleVisibility = NSWindowTitleHidden; w.titlebarSeparatorStyle = NSTitlebarSeparatorStyleNone;
    w.movableByWindowBackground = YES; w.releasedWhenClosed = NO;
    w.collectionBehavior = NSWindowCollectionBehaviorFullScreenPrimary; w.tabbingMode = NSWindowTabbingModeDisallowed;
    k->bar = [[NSToolbar alloc] initWithIdentifier:@"hex.capture-history"]; // gives the traffic lights their inset
    k->bar.displayMode = NSToolbarDisplayModeIconOnly;
    w.toolbarStyle = NSWindowToolbarStyleUnified; w.toolbar = k->bar;
    [w setContentSize:r.size];
    w.minSize = NSMakeSize(CH_MIN_W, CH_MIN_H);
    w.acceptsMouseMovedEvents = YES; w.autorecalculatesKeyViewLoop = NO;
    w.delegate = k;
    [w center];
    [w setFrameAutosaveName:@"HexCaptureHistory"];
}
static void ch_present(HexChController *k) {
    if (k->win.isMiniaturized) [k->win deminiaturize:nil];
    [k->win makeKeyAndOrderFront:nil];
    [NSApp activate];
}
#endif

static void ch_open_on_main(uint64_t gen) {
    if (ch_gen_now() != gen) return;
    if (g_ch_ctrl && g_ch_ctrl->view->openGen == gen) {
#ifndef HEX_PARITY_SNAPSHOT
        ch_present(g_ch_ctrl);
#endif
        return;
    }
    if (g_ch_ctrl) { NSWindow *old = g_ch_ctrl->win; ch_tear_down_ctrl(g_ch_ctrl); [old orderOut:nil]; }
    HexChController *k = g_ch_ctrl = [HexChController new];
    __weak HexChController *wk = k;
#ifdef HEX_PARITY_SNAPSHOT
    (void)wk; // tests never make a window
    k->view = ch_open_view(NSMakeRect(0, 0, CH_WIN_W, CH_WIN_H), gen);
    k->view->player->headless = YES;
    k->view->onClose = ^{ ch_finish(gen); if (g_ch_ctrl && g_ch_ctrl->view->openGen == gen) ch_tear_down_ctrl(g_ch_ctrl); };
#else
    ch_make_window(k);
    HexChView *v = k->view = ch_open_view(k->win.contentView.bounds, gen);
    v.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [v installLiveViews];
    v->onClose = ^{ HexChController *s = wk; if (s) { if (s->win.attachedSheet) [s->win endSheet:s->win.attachedSheet]; [s->win close]; } };
    v->onTheme = ^{ HexChController *s = wk; if (s && s->view) ch_theme_window(s); };
    k->win.contentView = v;
    k->win.initialFirstResponder = v;
    [k->win makeFirstResponder:v];
    ch_theme_window(k);
    ch_sync(v);
    ch_present(k);
#endif
}
static HexChView *ch_live(uint64_t gen) { return g_ch_ctrl && g_ch_ctrl->view && g_ch_ctrl->view->openGen == gen ? g_ch_ctrl->view : nil; }
static void ch_set_live(uint64_t gen, void (^fn)(HexChView *)) {
    ch_on_main(^{ @autoreleasepool { HexChView *v = ch_live(gen); if (v) fn(v); } });
}

// ---- C ABI ----
uint64_t hex_mac_capture_history_open(void) {
#ifndef HEX_PARITY_SNAPSHOT
    if (!NSApp) return 0; // headless: the host falls back to the companion
#endif
    pthread_mutex_lock(&g_ch_lock);
    if (!g_ch_open) { g_ch_gen++; g_ch_open = 1; }
    uint64_t gen = g_ch_gen;
    pthread_mutex_unlock(&g_ch_lock);
    ch_on_main(^{ @autoreleasepool { ch_open_on_main(gen); } });
    return 1;
}
uint64_t hex_mac_capture_history_is_open(void) { pthread_mutex_lock(&g_ch_lock); uint64_t o = (uint64_t)g_ch_open; pthread_mutex_unlock(&g_ch_lock); return o; }
void hex_mac_capture_history_close(void) {
    uint64_t gen = ch_gen_now();
    ch_finish(gen);
    ch_on_main(^{ @autoreleasepool {
        if (!ch_live(gen)) return;
        HexChController *k = g_ch_ctrl;
        ch_tear_down_ctrl(k);
        [k->win close];
    } });
}
uint64_t hex_mac_capture_history_set_config(uint64_t flags, uint64_t retention_days, uint64_t used_bytes, uint64_t cap_bytes) {
    if ((flags & CH_CFG_OCR_MODE_MASK) >> CH_CFG_OCR_MODE_SHIFT > 2 || (flags & CH_CFG_THEME_MASK) >> CH_CFG_THEME_SHIFT > 2) return 0;
    ChConfig c = { flags, retention_days ? MIN(retention_days, 3650ull) : 7, used_bytes, cap_bytes };
    pthread_mutex_lock(&g_ch_lock); g_ch_cfg = c; uint64_t gen = g_ch_gen; pthread_mutex_unlock(&g_ch_lock);
    ch_set_live(gen, ^(HexChView *v) { ch_set_config(v, c); });
    return 1;
}
uint64_t hex_mac_capture_history_set_items(const uint8_t *json, uint64_t json_len) {
    @autoreleasepool {
        NSArray *items = ch_parse_items(json, json_len);
        if (!items) return 0;
        pthread_mutex_lock(&g_ch_lock); g_ch_items = items; uint64_t gen = g_ch_gen; pthread_mutex_unlock(&g_ch_lock);
        ch_set_live(gen, ^(HexChView *v) { ch_set_items(v, items); });
        return 1;
    }
}
uint64_t hex_mac_capture_history_set_state(uint64_t kind, uint64_t code, const uint8_t *payload, uint64_t payload_len) {
    static const uint64_t maxCode[] = { 0, 2, UINT64_MAX, CH_SEND_FAILED, CH_SEND_FAILED, 2, 1, UINT64_MAX };
    if (kind < CH_STATE_TOAST || kind > CH_STATE_EXPORT_DIR || code > maxCode[kind]) return 0;
    if ((payload_len && !payload) || payload_len > CH_MAX_PAYLOAD || (kind == CH_STATE_COPIED && !code)) return 0;
    if (kind == CH_STATE_OCR_RESULT && !payload_len) return 0;
    if (kind == CH_STATE_EXPORT_DIR && (payload_len >= 4096 || (payload_len && memchr(payload, 0, (size_t)payload_len)))) return 0;
    @autoreleasepool {
        NSString *s = payload_len ? [[NSString alloc] initWithBytes:payload length:(NSUInteger)payload_len encoding:NSUTF8StringEncoding] : @"";
        if (!s) return 0;
        if (kind == CH_STATE_EXPORT_DIR) {
            pthread_mutex_lock(&g_ch_lock); g_ch_export_dir = s.stringByExpandingTildeInPath; pthread_mutex_unlock(&g_ch_lock);
            return 1;
        }
        ch_set_live(ch_gen_now(), ^(HexChView *v) { ch_apply_state(v, kind, code, s); });
        return 1;
    }
}
uint64_t hex_mac_capture_history_poll(uint64_t *out_action, uint64_t action_cap, uint8_t *out_payload, uint64_t out_cap) {
    if (!out_action || !action_cap) return 0; // nowhere to put it: leave the event queued
    out_action[0] = CH_EVT_NONE;
    @autoreleasepool {
        pthread_mutex_lock(&g_ch_lock);
        NSArray *e = g_ch_events.firstObject;
        if (e) [g_ch_events removeObjectAtIndex:0];
        pthread_mutex_unlock(&g_ch_lock);
        if (!e) return 0;
        out_action[0] = [e[0] unsignedLongLongValue];
        NSData *d = e[1];
        if (!out_payload || !out_cap || !d.length) return 0;
        uint64_t n = hex_utf8_safe_prefix((const char *)d.bytes, d.length, out_cap);
        memcpy(out_payload, d.bytes, (size_t)n);
        return n;
    }
}

#ifdef HEX_PARITY_SNAPSHOT
// Beyond the nine required scenes: video, sidecar, expanded_video, expanded_ocr, expanded_details, search,
// empty, undo, shortcuts, send, confirm, both, overlay.
NSView *hex_snap_capture_history(NSString *scene, BOOL dark) {
    NSString *s = scene.length ? scene : @"default";
    BOOL (^is)(NSString *) = ^(NSString *n) { return [s isEqualToString:n]; };
    CGSize sz = is(@"narrow_608") ? CGSizeMake(608, 560) : is(@"overlay") ? CGSizeMake(860, 700) : CGSizeMake(CH_WIN_W, CH_WIN_H);
    HexChView *v = [[HexChView alloc] initWithFrame:CGRectMake(0, 0, sz.width, sz.height)];
    v->snap = YES; v->dark = dark; v->configured = YES; v->panesTouched = YES; v->player->headless = YES;
    v.appearance = [NSAppearance appearanceNamed:dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    v->fixedNow = 1000; v->fixedWall = ch_mock_at(2026, 12, 30, 15, 0);
    v->cfg = (ChConfig){ CH_CFG_HISTORY_ENABLED | CH_CFG_DEFAULT_RAIL | CH_CFG_REMEMBER_PANES | CH_CFG_SAVE_OCR_CAPTURES | (2ull << CH_CFG_OCR_MODE_SHIFT),
                         7, 142ull << 20, 512ull << 20 };
    NSArray *items = ch_mock_items(v->media);
    if (is(@"history_off")) { v->cfg.flags &= ~CH_CFG_HISTORY_ENABLED; v->cfg.used = 0; }
    v->inspOn = [@[ @"inspector", @"ocr_inspector", @"video", @"sidecar", @"both", @"overlay", @"send" ] containsObject:s];
    v->railOn = !is(@"collapsed") && !is(@"overlay");
    ch_set_items(v, is(@"history_off") || is(@"empty") ? @[] : items);
    if (is(@"hover")) { v->hoverId = @"m0"; v->hoverId2 = @"m4"; }
    if (is(@"ocr_inspector")) ch_select(v, 2);
    if (is(@"video") || is(@"expanded_video")) ch_select(v, 4);
    if (is(@"sidecar")) ch_select(v, 8);
    if (is(@"collapsed")) v->scroll[CH_SC_GRID] = 90;
    if (is(@"both")) v->scroll[CH_SC_GRID] = 120;
    if ([s hasPrefix:@"expanded"]) {
        ch_expand(v, is(@"expanded_video") ? 4 : is(@"expanded_ocr") ? 7 : is(@"expanded_details") ? 1 : 0);
    }
    if (v->player->ident) v->player->pos = 4.2;
    if (is(@"settings")) ch_open_sheet(v, CH_SHEET_SETTINGS, nil);
    if (is(@"shortcuts")) ch_open_sheet(v, CH_SHEET_KEYS, nil);
    if (is(@"confirm")) ch_open_sheet(v, CH_SHEET_CONFIRM, @"m0");
    if (is(@"search")) ch_set_query(v, @"glass");
    if (is(@"undo")) ch_apply_state(v, CH_STATE_UNDO, 7000, @"Screenshot 2026-12-30 14.09.12.png");
    if (is(@"send")) {
        ch_plan(v);
        ch_act(v, (ChHit){ ch_rect_of(v, CH_A_SEND, -1), CH_A_SEND, -1 });
        ch_apply_state(v, CH_STATE_SESSIONS, CH_SEND_READY, @"s1\tHistory window layout\thex\t1\ns2\tFix picker crosshair\thex\t0\ns3\tSidebar scroll clamping\topencode\t0\ns4\tBackend warmup\ttranscribe\t1\ns5\tRelease notes draft\tdocs\t0\ns6\tShortcut map\topencode\t0");
    }
    ch_dirty(v); ch_plan(v);
    return v;
}
#endif
