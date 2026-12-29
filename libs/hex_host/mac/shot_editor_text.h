// Screenshot Editor v4: multiline on-canvas NSTextView, single-line popup input
// helpers (Comment & Send search), comment summary, and sessions TSV parser.
#ifndef HEX_SHOT_EDITOR_TEXT_H
#define HEX_SHOT_EDITOR_TEXT_H

#import "shot_editor_glass.h"

@interface HexSeTextView : NSTextView
@property (nonatomic, copy) void (^onCommit)(void);
@property (nonatomic, copy) void (^onEscape)(void);
@property (nonatomic, copy) NSString *placeholder;
@end

@implementation HexSeTextView
- (void)keyDown:(NSEvent *)ev {
    if (!self.hasMarkedText) {
        if (ev.keyCode == 36 || ev.keyCode == 76) {
            NSEventModifierFlags mods = ev.modifierFlags & (NSEventModifierFlagShift | NSEventModifierFlagCommand |
                                                            NSEventModifierFlagControl | NSEventModifierFlagOption);
            if (mods == NSEventModifierFlagShift) {
                [self insertNewline:nil];
                return;
            }
            if (mods == 0) {
                if (self.onCommit) self.onCommit();
                return;
            }
        } else if (ev.keyCode == 53) {
            if (self.onEscape) self.onEscape();
            return;
        }
    }
    [super keyDown:ev];
}

- (void)doCommandBySelector:(SEL)sel {
    if (sel == @selector(insertNewlineIgnoringFieldEditor:)) {
        [self insertNewline:nil];
        return;
    }
    if (sel == @selector(insertNewline:)) {
        if (NSApp.currentEvent.modifierFlags & NSEventModifierFlagShift) [self insertNewline:nil];
        else if (self.onCommit) self.onCommit();
        return;
    }
    if (sel == @selector(cancelOperation:)) {
        if (self.onEscape) self.onEscape();
        return;
    }
    [super doCommandBySelector:sel];
}

- (void)drawRect:(NSRect)dirtyRect {
    [super drawRect:dirtyRect];
    if (self.string.length == 0 && self.placeholder.length > 0 && !self.hasMarkedText) {
        NSFont *f = self.font ?: [NSFont systemFontOfSize:14.0];
        NSColor *c = [(self.textColor ?: [NSColor labelColor]) colorWithAlphaComponent:0.45];
        [self.placeholder drawAtPoint:NSMakePoint(0.0, 0.0)
                       withAttributes:@{ NSFontAttributeName: f, NSForegroundColorAttributeName: c }];
    }
}
@end

static inline BOOL se_text_allow_change(NSTextView *tv, NSRange range, NSString *replacement) {
    if (!replacement) return YES;
    NSUInteger cur = tv.string.length;
    if (range.location == NSNotFound || range.location > cur || range.length > cur - range.location) return NO;
    return (cur - range.length + replacement.length) <= (NSUInteger)SE_MAX_TEXT_UTF16;
}

static inline NSString *se_text_trim(NSString *s) {
    if (!s.length) return @"";
    return [s stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
}

static inline void se_text_apply_style(HexSeTextView *tv, SeStyle style, CGFloat fszPt) {
    NSFont *f = se_mark_font(style.text, fmax(fszPt, 4.0));
    BOOL backed = se_text_is_backed(style.text);
    NSColor *ink = se_nscolor(se_rgba(backed ? se_contrast_ink(style.color) : style.color, 1.0));
    tv.font = f;
    tv.textColor = ink;
    tv.insertionPointColor = ink;
    tv.drawsBackground = backed;
    tv.backgroundColor = backed ? se_nscolor(se_rgba(style.color, (CGFloat)style.bgOpacity / 100.0)) : [NSColor clearColor];
}

static inline HexSeTextView *se_text_make_canvas_view(NSString *initial, SeStyle style, CGFloat fszPt,
                                                      id<NSTextViewDelegate> delegate) {
    HexSeTextView *tv = [[HexSeTextView alloc] initWithFrame:NSMakeRect(0, 0, 120, fmax(fszPt * 1.25, 20.0))];
    tv.richText = NO;
    tv.importsGraphics = NO;
    tv.allowsUndo = YES;
    tv.focusRingType = NSFocusRingTypeNone;
    tv.textContainerInset = NSZeroSize;
    tv.textContainer.lineFragmentPadding = 0.0;
    tv.textContainer.widthTracksTextView = YES;
    tv.textContainer.heightTracksTextView = NO;
    tv.horizontallyResizable = NO;
    tv.verticallyResizable = YES;
    tv.placeholder = @"Type…";
    tv.string = initial ?: @"";
    se_text_apply_style(tv, style, fszPt);
    tv.delegate = delegate;
    return tv;
}

static inline CGFloat se_text_remaining_width_px(CGPoint originPx, CGSize shotPx, CGFloat scale) {
    CGFloat minW = SE_TEXT_MIN_W_PT * fmax(scale, 1.0);
    return fmax(shotPx.width - originPx.x, fmin(minW, fmax(shotPx.width, 1.0)));
}

static inline void se_text_sync_canvas_view(HexSeTextView *tv, const SeState *st, const SeLayout *L) {
    if (!tv || !st || !L) return;
    CGFloat fit = fmax(L->fit, 1e-4);
    CGFloat scale = fmax(L->scale, 1.0);
    CGFloat fsz = fmax((CGFloat)st->typingStyle.size * scale * fit, 4.0);
    se_text_apply_style(tv, st->typingStyle, fsz);

    CGFloat remPx = se_text_remaining_width_px(st->typingAt, L->shotPx, scale);
    CGFloat maxWPx = (st->typingMaxWidth > 1.0) ? fmin(st->typingMaxWidth, remPx) : remPx;
    CGFloat maxWPt = fmax(maxWPx * fit, 40.0);

    NSString *probe = tv.string.length ? tv.string : (tv.placeholder ?: @"");
    CGSize sz = se_measure_text_block(probe, st->typingStyle.text, fsz, maxWPt);
    CGFloat w = (st->typingMaxWidth > 1.0)
        ? maxWPt
        : fmin(fmax(sz.width + ceil(fsz * 0.6) + 8.0, fmin(96.0, maxWPt)), maxWPt);
    CGFloat h = fmax(sz.height + 4.0, ceil(fsz * 1.25) + 4.0);

    CGFloat ox = L->panel.origin.x + L->image.origin.x + (st->typingAt.x - L->viewport.origin.x) * fit;
    CGFloat oy = L->panel.origin.y + L->image.origin.y + (st->typingAt.y - L->viewport.origin.y) * fit;
    tv.frame = CGRectMake(ox, oy, ceil(w), ceil(h));
    tv.textContainer.containerSize = CGSizeMake(ceil(w), 1e6);
}

static inline CGRect se_text_inline_frame(CGRect inputR) {
    if (CGRectIsEmpty(inputR)) return CGRectZero;
    CGFloat h = fmin(20.0, fmax(inputR.size.height, 16.0));
    CGFloat y = inputR.origin.y + floor((inputR.size.height - h) * 0.5);
    return CGRectMake(inputR.origin.x, y, inputR.size.width, h);
}

static inline NSTextField *se_text_make_inline_field(NSString *txt, NSString *ph, CGRect frame,
                                                     NSFont *font, NSColor *color, id<NSTextFieldDelegate> delegate) {
    NSTextField *tf = [[NSTextField alloc] initWithFrame:frame];
    tf.bordered = NO;
    tf.drawsBackground = NO;
    tf.focusRingType = NSFocusRingTypeNone;
    tf.font = font;
    tf.textColor = color;
    tf.placeholderString = ph ?: @"";
    tf.stringValue = txt ?: @"";
    tf.cell.usesSingleLineMode = YES;
    tf.cell.wraps = NO;
    tf.cell.scrollable = YES;
    tf.delegate = delegate;
    return tf;
}

static inline NSString *se_text_sanitize_single_line(NSString *s) {
    if (!s.length) return @"";
    NSString *r = [s stringByReplacingOccurrencesOfString:@"\r\n" withString:@" "];
    r = [r stringByReplacingOccurrencesOfString:@"\r" withString:@" "];
    r = [r stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
    r = [r stringByReplacingOccurrencesOfString:@"\t" withString:@" "];
    return se_text_trim(r);
}

static inline NSString *se_text_comments_summary(NSArray<SeMark *> *marks) {
    NSMutableArray<NSString *> *parts = [NSMutableArray array];
    for (SeMark *m in marks) {
        if (m.isImage || m.tool != SE_TOOL_ARROW || !m.comment.length) continue;
        NSString *clean = se_text_sanitize_single_line(m.comment);
        if (clean.length) [parts addObject:clean];
    }
    return parts.count ? [parts componentsJoinedByString:@"; "] : @"";
}

static inline NSArray<SeSendRow *> *se_parse_sessions_tsv(const uint8_t *tsv, uint64_t tsv_len) {
    NSMutableArray<SeSendRow *> *out = [NSMutableArray array];
    if (!tsv || tsv_len == 0) return out;
    NSString *raw = [[NSString alloc] initWithBytes:tsv length:(NSUInteger)tsv_len encoding:NSUTF8StringEncoding];
    if (!raw.length) return out;
    NSArray<NSString *> *lines = [raw componentsSeparatedByString:@"\n"];
    for (NSString *line in lines) {
        NSString *row = [line hasSuffix:@"\r"] ? [line substringToIndex:line.length - 1] : line;
        if (!row.length) continue;
        NSArray<NSString *> *cols = [row componentsSeparatedByString:@"\t"];
        NSString *sid = cols.count > 0 ? cols[0] : @"";
        if (!sid.length) continue;
        NSString *title = (cols.count > 1 && cols[1].length) ? cols[1] : sid;
        NSString *dir = cols.count > 2 ? cols[2] : @"";
        NSString *busyStr = cols.count > 3 ? cols[3].lowercaseString : @"";
        BOOL busy = [busyStr isEqualToString:@"1"] || [busyStr isEqualToString:@"true"];
        [out addObject:[SeSendRow session:sid title:title folder:dir busy:busy]];
    }
    return out;
}

static inline NSString *se_text_begin_state(SeState *st, NSArray<SeMark *> *marks, CGPoint shotPt, NSInteger idx) {
    st->popup = SE_POPUP_NONE;
    st->isTyping = YES;
    st->editingTextIdx = idx;
    if (idx >= 0 && (NSUInteger)idx < marks.count) {
        SeMark *m = marks[(NSUInteger)idx];
        st->typingAt = m.points[0].pointValue;
        st->typingStyle = m.style;
        st->typingMaxWidth = m.maxWidth;
        return m.text ?: @"";
    }
    st->typingAt = shotPt;
    st->typingStyle = st->toolStyles[SE_TOOL_TEXT];
    st->typingMaxWidth = 0.0;
    return @"";
}

static inline HexSeTextView *se_text_mount_canvas(NSView *parent, NSView *glass, NSString *init,
                                                  const SeState *st, const SeLayout *L,
                                                  id<NSTextViewDelegate> del, BOOL selAll,
                                                  void (^onDone)(void)) {
    if (!parent || st->snapshotMode) return nil;
    CGFloat fsz = (CGFloat)st->typingStyle.size * L->scale * L->fit;
    HexSeTextView *tv = se_text_make_canvas_view(init, st->typingStyle, fsz, del);
    tv.onCommit = onDone;
    tv.onEscape = onDone; // #4658: commit non-empty text, discard blank
    if (glass) [parent addSubview:tv positioned:NSWindowBelow relativeTo:glass];
    else [parent addSubview:tv];
    se_text_sync_canvas_view(tv, st, L);
    [parent.window makeFirstResponder:tv];
    if (selAll) [tv selectAll:nil];
    return tv;
}

static inline NSTextField *se_text_mount_field(NSView *parent, NSView *glass, NSString *txt, NSString *ph,
                                               CGRect inputR, BOOL dark, BOOL snapshotMode,
                                               id<NSTextFieldDelegate> del, BOOL selAll) {
    if (!parent || snapshotMode) return nil;
    NSTextField *tf = se_text_make_inline_field(txt, ph, se_text_inline_frame(inputR),
                                                hg_font(HG_F_LEAD), hg_ink(dark, HG_INK), del);
    if (glass) [parent addSubview:tf positioned:NSWindowAbove relativeTo:glass];
    else [parent addSubview:tf];
    [parent.window makeFirstResponder:tf];
    if (selAll) [tf selectText:nil];
    return tf;
}

static inline void se_text_commit_typing(SeState *st, NSMutableArray<SeMark *> *marks,
                                         NSString *raw, CGSize shotPx, BOOL save,
                                         void (^pushUndo)(void)) {
    NSString *trimmed = se_text_trim(raw);
    st->toolStyles[SE_TOOL_TEXT] = st->typingStyle;
    if (save && trimmed.length) {
        CGFloat sc = fmax(st->shotScale, 1.0);
        CGFloat remW = se_text_remaining_width_px(st->typingAt, shotPx, sc);
        CGFloat mw = st->typingMaxWidth > 1.0 ? fmin(st->typingMaxWidth, remW) : 0.0;
        if (mw <= 0.0) {
            CGSize nat = se_measure_text_block(trimmed, st->typingStyle.text, (CGFloat)st->typingStyle.size * sc, 0.0);
            if (nat.width > remW) mw = remW;
        }
        CGRect boundsPx = CGRectMake(0.0, 0.0, shotPx.width, shotPx.height);
        CGPoint origin = se_clamp_text_origin(st->typingAt, trimmed, st->typingStyle, mw, sc, boundsPx);
        if (pushUndo) pushUndo();
        if (st->editingTextIdx >= 0 && (NSUInteger)st->editingTextIdx < marks.count) {
            SeMark *m = marks[(NSUInteger)st->editingTextIdx];
            m.text = trimmed;
            m.style = st->typingStyle;
            m.maxWidth = mw;
            m.points[0] = [NSValue valueWithPoint:origin];
        } else if ((NSInteger)marks.count < SE_MAX_MARKS) {
            SeMark *m = [SeMark markWithTool:SE_TOOL_TEXT at:origin style:st->typingStyle];
            m.text = trimmed;
            m.maxWidth = mw;
            [marks addObject:m];
        }
        st->renderGen++;
    }
    st->isTyping = NO;
    st->editingTextIdx = -1;
    st->typingMaxWidth = 0.0;
}

static inline void se_text_commit_comment(SeState *st, NSMutableArray<SeMark *> *marks,
                                          NSString *raw, BOOL save, void (^pushUndo)(void)) {
    NSString *trimmed = se_text_trim(raw);
    if (save && st->commentMarkIdx >= 0 && (NSUInteger)st->commentMarkIdx < marks.count) {
        SeMark *m = marks[(NSUInteger)st->commentMarkIdx];
        if (![m.comment isEqualToString:trimmed]) {
            if (pushUndo) pushUndo();
            m.comment = trimmed;
            st->renderGen++;
        }
    }
    st->popup = SE_POPUP_NONE;
    st->commentMarkIdx = -1;
}

static inline BOOL se_text_handle_field_cmd(SeState *st, NSArray<SeSendRow *> *rows, NSString *query,
                                            SEL sel, void (^onExecSend)(NSInteger),
                                            void (^onCommit)(BOOL), void (^onDirty)(void)) {
    if (sel == @selector(insertNewline:)) {
        if (st->popup == SE_POPUP_SEND) { if (onExecSend) onExecSend(st->sendSelected); }
        else if (onCommit) onCommit(YES);
        return YES;
    }
    if (sel == @selector(cancelOperation:)) {
        if (onCommit) onCommit(NO);
        return YES;
    }
    if (st->popup == SE_POPUP_SEND) {
        NSInteger cnt = (NSInteger)se_filter_send_rows(rows, query).count;
        if (sel == @selector(moveDown:) && cnt > 0) {
            st->sendSelected = (st->sendSelected + 1) % cnt;
            if (onDirty) onDirty();
            return YES;
        }
        if (sel == @selector(moveUp:) && cnt > 0) {
            st->sendSelected = (st->sendSelected + cnt - 1) % cnt;
            if (onDirty) onDirty();
            return YES;
        }
    }
    return NO;
}

#endif // HEX_SHOT_EDITOR_TEXT_H
