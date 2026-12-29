// Screenshot Editor v4: pointer, drag, resize, zoom/pan, scroll, pinch,
// drag-and-drop/paste image layers, cursor, narrate rect, and hit-dispatch helpers.
#ifndef HEX_SHOT_EDITOR_INPUT_H
#define HEX_SHOT_EDITOR_INPUT_H

#import "shot_editor_text.h"

typedef NS_ENUM(NSInteger, SeDragKind) {
    SE_DRAG_NONE = 0,
    SE_DRAG_DRAW,
    SE_DRAG_MOVE,
    SE_DRAG_RESIZE,
    SE_DRAG_CROP,
    SE_DRAG_SLIDER,
    SE_DRAG_PAN,
};

@protocol HexShotEditorDelegate <NSObject>
- (void)editorDidRequestCopy;
- (void)editorDidRequestSave;
- (void)editorDidRequestSaveAs;
- (void)editorDidRequestPin;
- (void)editorDidRequestReveal;
- (void)editorDidRequestTrash;
- (void)editorDidRequestNarrate;
- (void)editorDidRequestSendToSession:(NSString *)sessionId;
- (void)editorDidRequestClose;
@end

typedef struct {
    SeDragKind kind;
    int handle;
    CGPoint startShot, startView, startPan;
    CGRect startRect;
    CGFloat startMaxW;
    BOOL pushedUndo;
} SeDragState;

@protocol HexSeInputHost <NSObject>
- (SeState *)seState;
- (SeLayout *)seLayout;
- (SeHitList *)seHits;
- (SeDragState *)seDrag;
- (NSMutableArray<SeMark *> *)marks;
- (SeMark *)draftMark;
- (void)setDraftMark:(SeMark *)m;
- (NSArray<NSValue *> *)dragStartPts;
- (void)setDragStartPts:(NSArray<NSValue *> *)pts;
- (NSTextField *)inlineField;
- (NSWindow *)window;
- (id<HexShotEditorDelegate>)delegate;
- (void)pushUndo;
- (void)undoAction;
- (void)redoAction;
- (void)pickTool:(SeTool)tool;
- (void)deleteSelected;
- (void)clearAll;
- (void)applyStyle:(SeStyle)ns pushUndo:(BOOL)pu;
- (void)setZoomMode:(SeZoomMode)mode zoom:(CGFloat)zoom;
- (void)zoomBy:(CGFloat)factor;
- (void)setSidebarOpen:(BOOL)open;
- (void)togglePopup:(SePopupKind)kind;
- (void)beginTextAt:(CGPoint)shotPt editIndex:(NSInteger)idx;
- (void)openCommentFor:(NSInteger)idx;
- (void)openSendPopover;
- (void)executeSendRow:(NSInteger)idx;
- (void)commitInlineInput:(BOOL)save;
- (void)clearCommentAndCommit;
- (void)beginSliderDragAt:(CGPoint)vp;
- (void)updateSliderAt:(CGPoint)vp;
- (BOOL)pasteImageFromPasteboard;
- (void)recomputeAndClampPan;
- (void)syncInlineFrames;
- (void)refreshCursorAt:(CGPoint)vp;
- (void)refreshCursorNow;
- (void)markDirty;
@end

static inline CGPoint se_shot_point_from_view(const SeLayout *L, CGPoint vp) {
    CGFloat ox = L->panel.origin.x + L->image.origin.x;
    CGFloat oy = L->panel.origin.y + L->image.origin.y;
    CGFloat fit = fmax(L->fit, 1e-4);
    CGFloat x = fmin(fmax(L->viewport.origin.x + (vp.x - ox) / fit, 0.0), L->shotPx.width);
    CGFloat y = fmin(fmax(L->viewport.origin.y + (vp.y - oy) / fit, 0.0), L->shotPx.height);
    return CGPointMake(x, y);
}

static inline BOOL se_point_in_any_plate(const SeLayout *L, CGPoint vp) {
    for (int i = 0; i < SE_PLATE_COUNT; i++) {
        CGRect r = se_plate_at(*L, i);
        if (!CGRectIsEmpty(r) && CGRectContainsPoint(r, vp)) return YES;
    }
    CGRect cp = CGRectIsEmpty(L->copy) ? CGRectZero : CGRectOffset(L->copy, L->panel.origin.x, L->panel.origin.y);
    return !CGRectIsEmpty(cp) && CGRectContainsPoint(cp, vp);
}

static inline uint8_t se_slider_value_at(const SeState *st, NSArray<SeMark *> *marks,
                                         CGRect track, CGPoint vp, BOOL *outIsDim) {
    BOOL isDim = (se_active_tool(st, marks) == SE_TOOL_SPOTLIGHT);
    if (outIsDim) *outIsDim = isDim;
    CGFloat denom = fmax(track.size.width - SE_SLIDER_KNOB, 1.0);
    CGFloat f = fmin(fmax((vp.x - track.origin.x - SE_SLIDER_KNOB * 0.5) / denom, 0.0), 1.0);
    return (uint8_t)llround((isDim ? 0 : 1) + f * (isDim ? 95 : 99));
}

static inline CGFloat se_current_eff_zoom(const SeState *st, const SeLayout *L) {
    if (st->zoomMode == SE_ZOOM_FIT) return L->effZoom > 0.0 ? L->effZoom : 1.0;
    return st->zoom > 0.0 ? st->zoom : (L->effZoom > 0.0 ? L->effZoom : 1.0);
}

static inline void se_zoom_around_point(SeState *st, const SeLayout *L, CGFloat factor, CGPoint anchor, BOOL useAnchor) {
    CGFloat cur = se_current_eff_zoom(st, L);
    CGFloat next = fmin(fmax(cur * factor, SE_ZOOM_MIN), SE_ZOOM_MAX);
    if (useAnchor && cur > 1e-4) {
        CGFloat ratio = next / cur;
        CGRect ir = CGRectOffset(L->image, L->panel.origin.x, L->panel.origin.y);
        CGPoint ic = CGPointMake(CGRectGetMidX(ir), CGRectGetMidY(ir));
        st->pan.x += (ic.x - anchor.x) * (ratio - 1.0);
        st->pan.y += (ic.y - anchor.y) * (ratio - 1.0);
    }
    st->zoomMode = SE_ZOOM_MANUAL;
    st->zoom = next;
}

static inline BOOL se_handle_scroll_wheel(SeState *st, const SeLayout *L, CGRect popupScrollR,
                                          CGRect sidebarScrollR, CGPoint vp, NSEvent *ev,
                                          BOOL *outNeedsClamp) {
    if (outNeedsClamp) *outNeedsClamp = NO;
    if (st->popup != SE_POPUP_NONE && !CGRectIsEmpty(popupScrollR) && CGRectContainsPoint(popupScrollR, vp)) {
        CGFloat maxY = fmax(0.0, st->popupMaxScrollY);
        st->popupScrollY = fmin(fmax(0.0, st->popupScrollY - ev.scrollingDeltaY), maxY);
        return YES;
    }
    if (st->sidebarOpen && !CGRectIsEmpty(sidebarScrollR) && CGRectContainsPoint(sidebarScrollR, vp)) {
        CGFloat maxY = fmax(0.0, st->sidebarMaxScrollY);
        st->sidebarScrollY = fmin(fmax(0.0, st->sidebarScrollY - ev.scrollingDeltaY), maxY);
        return YES;
    }
    if (ev.modifierFlags & NSEventModifierFlagCommand) {
        CGFloat dy = ev.hasPreciseScrollingDeltas ? ev.scrollingDeltaY * 0.005 : ev.scrollingDeltaY * 0.08;
        CGFloat factor = exp(fmin(fmax(dy, -0.5), 0.5));
        se_zoom_around_point(st, L, factor, vp, YES);
        if (outNeedsClamp) *outNeedsClamp = YES;
        return YES;
    }
    CGFloat mul = ev.hasPreciseScrollingDeltas ? 1.0 : 12.0;
    CGPoint np = CGPointMake(st->pan.x + ev.scrollingDeltaX * mul, st->pan.y + ev.scrollingDeltaY * mul);
    CGPoint clamped = se_clamp_pan(np, L->stage.size, L->image.size);
    if (fabs(clamped.x - st->pan.x) < 0.01 && fabs(clamped.y - st->pan.y) < 0.01) return NO;
    st->pan = clamped;
    if (outNeedsClamp) *outNeedsClamp = YES;
    return YES;
}

static inline NSCursor *se_cursor_for_point(const SeState *st, const SeLayout *L, const SeHitList *hits,
                                            CGPoint vp, SeDragKind dragKind, BOOL ptr) {
    if (dragKind == SE_DRAG_PAN) return [NSCursor closedHandCursor];
    if (ptr) return [NSCursor pointingHandCursor];
    if (se_hit_in_popup(hits, vp) || se_hit_in_sidebar(hits, vp) || se_point_in_any_plate(L, vp)) {
        return [NSCursor arrowCursor];
    }
    if (st->spaceHeld && st->popup == SE_POPUP_NONE) return [NSCursor openHandCursor];
    CGRect ir = CGRectOffset(L->image, L->panel.origin.x, L->panel.origin.y);
    if (CGRectContainsPoint(ir, vp) && st->popup == SE_POPUP_NONE) {
        if (st->tool == SE_TOOL_TEXT) return [NSCursor IBeamCursor];
        if (st->tool == SE_TOOL_SELECT) return [NSCursor arrowCursor];
        if (st->tool == SE_TOOL_HIGHLIGHT) return se_highlight_cursor() ?: [NSCursor crosshairCursor];
        return [NSCursor crosshairCursor];
    }
    return [NSCursor arrowCursor];
}

static inline void se_resize_mark(SeMark *m, int handle, CGPoint sp, CGRect startRect,
                                  NSArray<NSValue *> *startPts, CGFloat startMaxW,
                                  CGFloat scale, CGSize shotPx, BOOL shiftHeld) {
    if (!m || !m.points.count) return;
    if (!m.isImage && (m.tool == SE_TOOL_LINE || m.tool == SE_TOOL_ARROW)) {
        if (m.tool == SE_TOOL_ARROW && handle == SE_HANDLE_ARROW_BEND && m.points.count >= 2) {
            CGPoint a = m.points.firstObject.pointValue;
            CGPoint b = m.points.lastObject.pointValue;
            SeStyle s = m.style;
            if (s.arrowKind == SE_ARROW_STRAIGHT) {
                s.arrowKind = SE_ARROW_CURVED;
                m.style = s;
            }
            m.bend = se_arrow_bend_from_point(a, b, s.arrowKind, sp);
        } else {
            m.points[handle == 0 ? 0 : m.points.count - 1] = [NSValue valueWithPoint:sp];
        }
        return;
    }
    if (!m.isImage && m.tool == SE_TOOL_TEXT &&
        (handle == SE_HANDLE_TEXT_LEFT || handle == SE_HANDLE_TEXT_RIGHT)) {
        CGFloat sc = fmax(scale, 1.0);
        CGFloat minW = fmin(SE_TEXT_MIN_W_PT * sc, fmax(shotPx.width, 1.0));
        CGPoint orig = startPts.count ? startPts[0].pointValue : m.points[0].pointValue;
        CGFloat fsz = (CGFloat)m.style.size * sc;
        CGFloat curW = startMaxW > 1.0 ? startMaxW : se_measure_text_block(m.text, m.style.text, fsz, 0.0).width;
        curW = fmax(curW, minW);
        CGPoint target = orig;
        if (handle == SE_HANDLE_TEXT_RIGHT) {
            CGFloat maxAvail = fmax(shotPx.width - orig.x, minW);
            m.maxWidth = fmin(fmax(sp.x - orig.x, minW), maxAvail);
        } else {
            CGFloat rightX = fmin(orig.x + curW, shotPx.width);
            CGFloat newX = fmin(fmax(sp.x, 0.0), fmax(rightX - minW, 0.0));
            m.maxWidth = fmin(fmax(rightX - newX, minW), fmax(shotPx.width, 1.0));
            target = CGPointMake(newX, orig.y);
        }
        CGRect boundsPx = CGRectMake(0.0, 0.0, shotPx.width, shotPx.height);
        m.points[0] = [NSValue valueWithPoint:se_clamp_text_origin(target, m.text, m.style, m.maxWidth, sc, boundsPx)];
        return;
    }
    if (m.points.count < 2) return;
    CGFloat x0 = startRect.origin.x, y0 = startRect.origin.y;
    CGFloat x1 = CGRectGetMaxX(startRect), y1 = CGRectGetMaxY(startRect);
    CGFloat ax = (handle == 0 || handle == 3) ? x1 : x0;
    CGFloat ay = (handle == 0 || handle == 1) ? y1 : y0;
    CGFloat nx = sp.x, ny = sp.y;
    if (shiftHeld && startRect.size.width > 0.5 && startRect.size.height > 0.5) {
        CGFloat aspect = startRect.size.width / startRect.size.height;
        CGFloat dx = nx - ax, dy = ny - ay;
        CGFloat sx = dx < 0.0 ? -1.0 : 1.0, sy = dy < 0.0 ? -1.0 : 1.0;
        CGFloat w = fabs(dx), h = fabs(dy);
        if (w / aspect >= h) h = w / aspect;
        else w = h * aspect;
        nx = ax + sx * w;
        ny = ay + sy * h;
    }
    m.points[0] = [NSValue valueWithPoint:CGPointMake(fmin(ax, nx), fmin(ay, ny))];
    m.points[1] = [NSValue valueWithPoint:CGPointMake(fmax(ax, nx), fmax(ay, ny))];
}

static inline BOOL se_pasteboard_has_image(NSPasteboard *pb) {
    if (!pb) return NO;
    if ([pb canReadItemWithDataConformingToTypes:@[UTTypePNG.identifier, UTTypeTIFF.identifier, UTTypeImage.identifier]]) {
        return YES;
    }
    NSDictionary *opts = @{
        NSPasteboardURLReadingFileURLsOnlyKey: @YES,
        NSPasteboardURLReadingContentsConformToTypesKey: @[UTTypeImage.identifier],
    };
    return [pb canReadObjectForClasses:@[NSURL.class] options:opts];
}

static inline NSImage *se_image_from_pasteboard(NSPasteboard *pb) {
    if (!pb) return nil;
    NSData *png = [pb dataForType:NSPasteboardTypePNG];
    if (png.length) {
        NSImage *img = [[NSImage alloc] initWithData:png];
        if (img && img.size.width > 0.0 && img.size.height > 0.0) return img;
    }
    NSData *tiff = [pb dataForType:NSPasteboardTypeTIFF];
    if (tiff.length) {
        NSImage *img = [[NSImage alloc] initWithData:tiff];
        if (img && img.size.width > 0.0 && img.size.height > 0.0) return img;
    }
    NSDictionary *opts = @{
        NSPasteboardURLReadingFileURLsOnlyKey: @YES,
        NSPasteboardURLReadingContentsConformToTypesKey: @[UTTypeImage.identifier],
    };
    NSArray<NSURL *> *urls = [pb readObjectsForClasses:@[NSURL.class] options:opts];
    for (NSURL *u in urls) {
        if (!u.isFileURL) continue;
        NSImage *img = [[NSImage alloc] initWithContentsOfURL:u];
        if (img && img.size.width > 0.0 && img.size.height > 0.0) return img;
    }
    return nil;
}

static inline CGRect se_image_drop_rect(NSImage *img, CGPoint centerPx, CGSize shotPx, CGFloat shotScale) {
    CGFloat w = 0.0, h = 0.0;
    CGImageRef cg = [img CGImageForProposedRect:NULL context:nil hints:nil];
    if (cg) {
        w = (CGFloat)CGImageGetWidth(cg);
        h = (CGFloat)CGImageGetHeight(cg);
    }
    if (w <= 0.0 || h <= 0.0) {
        CGFloat sc = fmax(shotScale, 1.0);
        w = img.size.width * sc;
        h = img.size.height * sc;
    }
    if (w <= 0.0 || h <= 0.0) { w = 120.0; h = 120.0; }
    CGFloat maxW = fmax(shotPx.width * 0.6, 16.0);
    CGFloat maxH = fmax(shotPx.height * 0.6, 16.0);
    if (w > maxW || h > maxH) {
        CGFloat k = fmin(maxW / w, maxH / h);
        w *= k;
        h *= k;
    }
    w = fmin(fmax(round(w), 1.0), fmax(shotPx.width, 1.0));
    h = fmin(fmax(round(h), 1.0), fmax(shotPx.height, 1.0));
    CGFloat x = fmin(fmax(round(centerPx.x - w * 0.5), 0.0), fmax(shotPx.width - w, 0.0));
    CGFloat y = fmin(fmax(round(centerPx.y - h * 0.5), 0.0), fmax(shotPx.height - h, 0.0));
    return CGRectMake(x, y, w, h);
}

static inline NSString *se_narrate_payload(NSView *view, const SeLayout *L) {
    if (!view || !view.window || !L) return nil;
    CGRect ir = CGRectOffset(L->image, L->panel.origin.x, L->panel.origin.y);
    CGRect clip = CGRectIsEmpty(L->stage)
        ? view.bounds
        : CGRectIntersection(view.bounds, CGRectOffset(L->stage, L->panel.origin.x, L->panel.origin.y));
    CGRect vis = CGRectIntersection(ir, clip);
    if (CGRectIsEmpty(vis)) vis = CGRectIntersection(ir, view.bounds);
    if (CGRectIsEmpty(vis)) return nil;
    NSRect winR = [view convertRect:vis toView:nil];
    NSRect screenR = [view.window convertRectToScreen:winR];
    NSScreen *primary = NSScreen.screens.firstObject ?: NSScreen.mainScreen;
    CGFloat primaryH = primary ? primary.frame.size.height : 0.0;
    CGFloat cgY = primaryH - NSMaxY(screenR);
    NSNumber *num = view.window.screen.deviceDescription[@"NSScreenNumber"];
    uint64_t dispId = num ? (uint64_t)num.unsignedIntValue : (uint64_t)CGMainDisplayID();
    return [NSString stringWithFormat:@"%llu\t%.2f\t%.2f\t%.2f\t%.2f",
            (unsigned long long)dispId, screenR.origin.x, cgY, screenR.size.width, screenR.size.height];
}

static inline BOOL se_dispatch_arrow_hit(id<HexSeInputHost> host, int tag) {
    SeState *st = [host seState];
    NSMutableArray<SeMark *> *marks = [host marks];
    SeStyle s = se_active_style(st, marks);
    BOOL isKind = (tag >= SE_HIT_ARROW_KIND_BASE && tag <= SE_HIT_ARROW_KIND_BASE + SE_ARROW_ELBOW);
    BOOL isStart = (tag >= SE_HIT_ARROW_START_BASE && tag <= SE_HIT_ARROW_START_BASE + SE_CAP_DOT);
    BOOL isEnd = (tag >= SE_HIT_ARROW_END_BASE && tag <= SE_HIT_ARROW_END_BASE + SE_CAP_DOT);
    if (!isKind && !isStart && !isEnd) return NO;
    SeArrowKind prevKind = s.arrowKind;
    if (isKind) s.arrowKind = (SeArrowKind)(tag - SE_HIT_ARROW_KIND_BASE);
    else if (isStart) s.arrowStartCap = (SeArrowCap)(tag - SE_HIT_ARROW_START_BASE);
    else s.arrowEndCap = (SeArrowCap)(tag - SE_HIT_ARROW_END_BASE);
    [host applyStyle:s pushUndo:YES];
    if (isKind && prevKind == SE_ARROW_STRAIGHT && s.arrowKind == SE_ARROW_CURVED &&
        st->selectedIdx >= 0 && (NSUInteger)st->selectedIdx < marks.count) {
        SeMark *m = marks[(NSUInteger)st->selectedIdx];
        if (!m.isImage && m.tool == SE_TOOL_ARROW && m.points.count >= 2 && fabs(m.bend) < 0.5) {
            m.bend = se_arrow_default_bend(m.points.firstObject.pointValue, m.points.lastObject.pointValue);
            st->renderGen++;
            [host markDirty];
        }
    }
    return YES;
}

static inline BOOL se_dispatch_zoom_hit(id<HexSeInputHost> host, int tag) {
    switch (tag) {
        case SE_HIT_ZOOM:     [host togglePopup:SE_POPUP_ZOOM]; return YES;
        case SE_HIT_ZOOM_IN:  [host zoomBy:1.25]; return YES;
        case SE_HIT_ZOOM_OUT: [host zoomBy:0.8]; return YES;
        case SE_HIT_ZOOM_FIT: [host setZoomMode:SE_ZOOM_FIT zoom:1.0]; return YES;
        case SE_HIT_ZOOM_50:  [host setZoomMode:SE_ZOOM_MANUAL zoom:0.5]; return YES;
        case SE_HIT_ZOOM_100: [host setZoomMode:SE_ZOOM_MANUAL zoom:1.0]; return YES;
        case SE_HIT_ZOOM_200: [host setZoomMode:SE_ZOOM_MANUAL zoom:2.0]; return YES;
        case SE_HIT_ZOOM_400: [host setZoomMode:SE_ZOOM_MANUAL zoom:4.0]; return YES;
        default: return NO;
    }
}

static inline void se_dispatch_hit(id<HexSeInputHost> host, int tag, CGPoint vp) {
    SeState *st = [host seState];
    NSMutableArray<SeMark *> *marks = [host marks];
    if (tag >= SE_HIT_TOOL_BASE && tag < SE_HIT_TOOL_BASE + SE_TOOL_COUNT) {
        [host pickTool:(SeTool)(tag - SE_HIT_TOOL_BASE)];
        return;
    }
    if (tag >= SE_HIT_PICKER_BASE && tag < SE_HIT_PICKER_BASE + SE_PK_COUNT) {
        SePickerKind pk = (SePickerKind)(tag - SE_HIT_PICKER_BASE);
        if (st->popup == SE_POPUP_PICKER && st->openPicker == pk) {
            st->popup = SE_POPUP_NONE;
        } else {
            if (!st->isTyping && st->popup != SE_POPUP_PICKER) [host commitInlineInput:YES];
            st->popup = SE_POPUP_PICKER;
            st->openPicker = pk;
            st->popupScrollY = 0.0;
        }
        [host markDirty];
        return;
    }
    if (se_dispatch_zoom_hit(host, tag) || se_dispatch_arrow_hit(host, tag)) return;
    switch (tag) {
        case SE_HIT_TOGGLE_FILL: {
            SeStyle s = se_active_style(st, marks);
            s.filled = !s.filled;
            [host applyStyle:s pushUndo:YES];
            return;
        }
        case SE_HIT_TOGGLE_COMMENT:
            if (st->selectedIdx >= 0 && (NSUInteger)st->selectedIdx < marks.count &&
                !marks[(NSUInteger)st->selectedIdx].isImage &&
                marks[(NSUInteger)st->selectedIdx].tool == SE_TOOL_ARROW) {
                [host openCommentFor:st->selectedIdx];
            } else {
                st->arrowComment = !st->arrowComment;
                [host markDirty];
            }
            return;
        case SE_HIT_SLIDER: [host beginSliderDragAt:vp]; return;
        case SE_HIT_CROP_RESET:
            if (st->hasCrop) {
                [host pushUndo];
                st->hasCrop = NO;
                st->crop = CGRectZero;
                st->renderGen++;
                [host recomputeAndClampPan];
            }
            return;
        case SE_HIT_CROP_DONE: st->tool = SE_TOOL_SELECT; [host recomputeAndClampPan]; return;
        case SE_HIT_UNDO: [host undoAction]; return;
        case SE_HIT_REDO: [host redoAction]; return;
        case SE_HIT_SEND: [host openSendPopover]; return;
        case SE_HIT_COPY: [[host delegate] editorDidRequestCopy]; return;
        case SE_HIT_CLOSE: [host commitInlineInput:YES]; [[host delegate] editorDidRequestClose]; return;
        case SE_HIT_MARKS_TOGGLE: [host setSidebarOpen:!st->sidebarOpen]; return;
        case SE_HIT_SIDEBAR_CLOSE: [host setSidebarOpen:NO]; return;
        case SE_HIT_SAVE:
            if (NSEvent.modifierFlags & NSEventModifierFlagOption) [[host delegate] editorDidRequestSaveAs];
            else [[host delegate] editorDidRequestSave];
            return;
        case SE_HIT_SHORTCUTS: [host togglePopup:SE_POPUP_SHORTCUTS]; return;
        case SE_HIT_TRASH: if (st->hasFile) [[host delegate] editorDidRequestTrash]; return;
        case SE_HIT_CLEAR: [host clearAll]; return;
        case SE_HIT_PIN: [[host delegate] editorDidRequestPin]; return;
        case SE_HIT_NARRATE: [[host delegate] editorDidRequestNarrate]; return;
        case SE_HIT_POPUP_CLOSE:
            if (st->popup == SE_POPUP_COMMENT || st->popup == SE_POPUP_SEND) [host commitInlineInput:NO];
            else { st->popup = SE_POPUP_NONE; st->popupScrollY = 0.0; [host markDirty]; }
            return;
        case SE_HIT_COMMENT_DELETE: [host clearCommentAndCommit]; return;
        case SE_HIT_COMMENT_SAVE: [host commitInlineInput:YES]; return;
        default: break;
    }
    if (tag >= SE_HIT_CHOICE_BASE && tag < SE_HIT_COMMENT_DELETE) {
        SeStyle s = se_apply_picker_choice(st->openPicker, se_active_tool(st, marks),
                                           se_active_style(st, marks), tag - SE_HIT_CHOICE_BASE);
        st->popup = SE_POPUP_NONE;
        [host applyStyle:s pushUndo:YES];
        return;
    }
    if (tag >= SE_HIT_MARK_PICK_BASE && tag < SE_HIT_MARK_PICK_BASE + SE_MAX_MARKS) {
        NSInteger i = tag - SE_HIT_MARK_PICK_BASE;
        if (i >= 0 && (NSUInteger)i < marks.count) {
            if (st->isTyping || st->popup != SE_POPUP_NONE) [host commitInlineInput:YES];
            st->tool = SE_TOOL_SELECT;
            st->selectedIdx = i;
            [host markDirty];
        }
        return;
    }
    if (tag >= SE_HIT_MARK_DEL_BASE && tag < SE_HIT_MARK_DEL_BASE + SE_MAX_MARKS) {
        NSInteger i = tag - SE_HIT_MARK_DEL_BASE;
        if (i >= 0 && (NSUInteger)i < marks.count) {
            if (st->popup == SE_POPUP_COMMENT && st->commentMarkIdx == i) [host commitInlineInput:NO];
            [host pushUndo];
            [marks removeObjectAtIndex:(NSUInteger)i];
            if (st->selectedIdx == i) st->selectedIdx = -1;
            else if (st->selectedIdx > i) st->selectedIdx--;
            if (st->commentMarkIdx > i) st->commentMarkIdx--;
            st->renderGen++;
            [host markDirty];
        }
        return;
    }
    if (tag >= SE_HIT_SEND_ROW_BASE && tag < SE_HIT_SEND_INPUT) {
        [host executeSendRow:tag - SE_HIT_SEND_ROW_BASE];
        return;
    }
    if (tag >= SE_HIT_PIN_BASE && tag < SE_HIT_PIN_BASE + SE_MAX_MARKS) {
        [host openCommentFor:tag - SE_HIT_PIN_BASE];
    }
}

static inline BOOL se_handle_escape(id<HexSeInputHost> host) {
    SeState *st = [host seState];
    if (st->isTyping) { [host commitInlineInput:YES]; return YES; }
    if (st->popup == SE_POPUP_COMMENT || st->popup == SE_POPUP_SEND) { [host commitInlineInput:NO]; return YES; }
    if (st->popup != SE_POPUP_NONE) { st->popup = SE_POPUP_NONE; st->popupScrollY = 0.0; [host markDirty]; return YES; }
    if (st->selectedIdx >= 0) { st->selectedIdx = -1; [host markDirty]; return YES; }
    if (st->tool == SE_TOOL_CROP) { st->tool = SE_TOOL_SELECT; [host recomputeAndClampPan]; return YES; }
    return NO;
}

static inline BOOL se_handle_return(id<HexSeInputHost> host) {
    SeState *st = [host seState];
    if (st->popup == SE_POPUP_SEND) { [host executeSendRow:st->sendSelected]; return YES; }
    if (st->isTyping || st->popup == SE_POPUP_COMMENT) { [host commitInlineInput:YES]; return YES; }
    if (st->tool == SE_TOOL_CROP) { st->tool = SE_TOOL_SELECT; [host recomputeAndClampPan]; return YES; }
    return NO;
}

static inline void se_handle_mouse_down(id<HexSeInputHost> host, CGPoint vp, NSEvent *ev) {
    SeState *st = [host seState];
    SeLayout *L = [host seLayout];
    SeHitList *hits = [host seHits];
    SeDragState *d = [host seDrag];
    NSMutableArray<SeMark *> *marks = [host marks];
    d->kind = SE_DRAG_NONE;
    d->pushedUndo = NO;
    int tag = se_hit_test(hits, vp, NULL);
    if (tag == SE_HIT_SEND_INPUT) {
        if ([host inlineField]) [[host window] makeFirstResponder:[host inlineField]];
        return;
    }
    if (tag != SE_HIT_NONE && tag != SE_HIT_POPUP_SHELL && tag != SE_HIT_SIDEBAR_SHELL) {
        se_dispatch_hit(host, tag, vp);
        return;
    }
    if (st->popup != SE_POPUP_NONE) {
        if (se_hit_in_popup(hits, vp)) return;
        [host commitInlineInput:YES];
    }
    if (se_hit_in_sidebar(hits, vp) || se_point_in_any_plate(L, vp)) return;
    if (st->isTyping) { [host commitInlineInput:YES]; return; }
    if (st->spaceHeld) {
        d->kind = SE_DRAG_PAN;
        d->startView = vp;
        d->startPan = st->pan;
        [[NSCursor closedHandCursor] set];
        return;
    }
    CGRect ir = CGRectOffset(L->image, L->panel.origin.x, L->panel.origin.y);
    CGFloat pad = st->tool == SE_TOOL_CROP ? 12.0 : 4.0;
    if (!CGRectContainsPoint(CGRectInset(ir, -pad, -pad), vp)) {
        if (st->hasWindow && [host window]) [[host window] performWindowDragWithEvent:ev];
        return;
    }
    CGPoint sp = se_shot_point_from_view(L, vp);
    d->startShot = sp;
    if (st->tool == SE_TOOL_CROP) {
        CGRect cr = st->hasCrop ? st->crop : CGRectMake(0, 0, L->shotPx.width, L->shotPx.height);
        int h = se_hit_crop_handle(cr, sp, L->fit);
        d->kind = SE_DRAG_CROP;
        d->handle = (h >= 0) ? h : 4;
        d->startRect = (h >= 0) ? cr : CGRectMake(sp.x, sp.y, 0, 0);
        if (h < 0) {
            [host pushUndo];
            d->pushedUndo = YES;
            st->hasCrop = YES;
            st->crop = d->startRect;
            st->renderGen++;
        }
        return;
    }
    if (st->tool == SE_TOOL_TEXT) {
        if (ev.clickCount == 2) {
            NSInteger hit = se_hit_test_marks(marks, sp, L->scale);
            if (hit >= 0 && !marks[(NSUInteger)hit].isImage && marks[(NSUInteger)hit].tool == SE_TOOL_TEXT) {
                [host beginTextAt:marks[(NSUInteger)hit].points[0].pointValue editIndex:hit];
                return;
            }
        }
        [host beginTextAt:sp editIndex:-1];
        return;
    }
    if (st->tool == SE_TOOL_SELECT) {
        if (st->selectedIdx >= 0 && (NSUInteger)st->selectedIdx < marks.count) {
            SeMark *sel = marks[(NSUInteger)st->selectedIdx];
            int h = se_hit_mark_handle(sel, sp, L->fit, L->scale);
            if (h >= 0) {
                d->kind = SE_DRAG_RESIZE;
                d->handle = h;
                d->startRect = [sel boundsWithScale:L->scale];
                d->startMaxW = sel.maxWidth;
                [host setDragStartPts:[sel.points copy]];
                return;
            }
        }
        NSInteger hit = se_hit_test_marks(marks, sp, L->scale);
        st->selectedIdx = hit;
        [host markDirty];
        if (hit >= 0) {
            SeMark *m = marks[(NSUInteger)hit];
            if (ev.clickCount == 2 && !m.isImage && m.tool == SE_TOOL_TEXT) {
                [host beginTextAt:m.points[0].pointValue editIndex:hit];
                return;
            }
            d->kind = SE_DRAG_MOVE;
            [host setDragStartPts:[m.points copy]];
        }
        return;
    }
    if ((NSInteger)marks.count >= SE_MAX_MARKS) return;
    d->kind = SE_DRAG_DRAW;
    [host setDraftMark:[SeMark markWithTool:st->tool at:sp style:st->toolStyles[st->tool]]];
    st->renderGen++;
    [host markDirty];
}

static inline void se_handle_mouse_dragged(id<HexSeInputHost> host, CGPoint vp, NSEvent *ev) {
    SeState *st = [host seState];
    SeLayout *L = [host seLayout];
    SeDragState *d = [host seDrag];
    NSMutableArray<SeMark *> *marks = [host marks];
    if (d->kind == SE_DRAG_SLIDER) { [host updateSliderAt:vp]; return; }
    if (d->kind == SE_DRAG_PAN) {
        CGPoint np = CGPointMake(d->startPan.x + (vp.x - d->startView.x), d->startPan.y + (vp.y - d->startView.y));
        st->pan = se_clamp_pan(np, L->stage.size, L->image.size);
        [host syncInlineFrames];
        [host markDirty];
        return;
    }
    CGPoint sp = se_shot_point_from_view(L, vp);
    SeMark *draft = [host draftMark];
    if (d->kind == SE_DRAG_DRAW && draft) {
        if (draft.tool == SE_TOOL_PEN) {
            CGPoint last = draft.points.lastObject.pointValue;
            if ((NSInteger)draft.points.count < SE_MAX_POINTS && hypot(sp.x - last.x, sp.y - last.y) >= 1.5) {
                [draft.points addObject:[NSValue valueWithPoint:sp]];
            }
        } else if (draft.points.count >= 2) {
            draft.points[1] = [NSValue valueWithPoint:sp];
            if (draft.tool == SE_TOOL_ARROW && draft.style.arrowKind == SE_ARROW_CURVED) {
                draft.bend = se_arrow_default_bend(draft.points[0].pointValue, sp);
            }
        }
    } else if (d->kind == SE_DRAG_MOVE && st->selectedIdx >= 0 && (NSUInteger)st->selectedIdx < marks.count) {
        CGFloat dx = sp.x - d->startShot.x, dy = sp.y - d->startShot.y;
        if (!d->pushedUndo && hypot(dx, dy) > 1.0) { [host pushUndo]; d->pushedUndo = YES; }
        SeMark *m = marks[(NSUInteger)st->selectedIdx];
        NSArray<NSValue *> *pts = [host dragStartPts];
        for (NSUInteger i = 0; i < pts.count && i < m.points.count; i++) {
            CGPoint o = pts[i].pointValue;
            m.points[i] = [NSValue valueWithPoint:CGPointMake(o.x + dx, o.y + dy)];
        }
    } else if (d->kind == SE_DRAG_RESIZE && st->selectedIdx >= 0 && (NSUInteger)st->selectedIdx < marks.count) {
        if (!d->pushedUndo) { [host pushUndo]; d->pushedUndo = YES; }
        BOOL shift = (ev.modifierFlags & NSEventModifierFlagShift) != 0;
        se_resize_mark(marks[(NSUInteger)st->selectedIdx], d->handle, sp, d->startRect,
                       [host dragStartPts], d->startMaxW, L->scale, L->shotPx, shift);
    } else if (d->kind == SE_DRAG_CROP) {
        if (!d->pushedUndo) { [host pushUndo]; d->pushedUndo = YES; }
        st->hasCrop = YES;
        st->crop = se_drag_crop_rect(d->startRect, d->startShot, sp, d->handle, L->shotPx);
    } else {
        return;
    }
    st->renderGen++;
    [host markDirty];
}

static inline void se_handle_mouse_up(id<HexSeInputHost> host, CGPoint vp) {
    SeState *st = [host seState];
    SeLayout *L = [host seLayout];
    SeDragState *d = [host seDrag];
    NSMutableArray<SeMark *> *marks = [host marks];
    BOOL wasPan = (d->kind == SE_DRAG_PAN);
    SeMark *draft = [host draftMark];
    if (d->kind == SE_DRAG_DRAW && draft) {
        BOOL keep = (draft.tool == SE_TOOL_PEN);
        if (!keep && draft.points.count >= 2) {
            CGPoint a = draft.points.firstObject.pointValue, b = draft.points.lastObject.pointValue;
            keep = hypot(b.x - a.x, b.y - a.y) >= 4.0 * L->scale;
        }
        [host setDraftMark:nil];
        if (keep) {
            [host pushUndo];
            [marks addObject:draft];
            if (draft.tool == SE_TOOL_ARROW && st->arrowComment) {
                [host openCommentFor:(NSInteger)marks.count - 1];
            }
        }
        st->renderGen++;
        [host markDirty];
    }
    d->kind = SE_DRAG_NONE;
    if (wasPan) [host refreshCursorAt:vp];
}

static inline NSEvent *se_handle_key_event(NSEvent *e, NSWindow *win, id<HexSeInputHost> host) {
    if (!win || !host || e.window != win) return e;
    SeState *st = [host seState];
    if (e.type == NSEventTypeKeyUp) {
        if (e.keyCode == 49 && st->spaceHeld) { st->spaceHeld = NO; [host refreshCursorNow]; return nil; }
        return e;
    }
    if ([win.firstResponder isKindOfClass:[NSTextView class]]) return e;
    NSEventModifierFlags m = e.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagShift |
                                                NSEventModifierFlagOption | NSEventModifierFlagControl);
    NSString *ch = e.charactersIgnoringModifiers.lowercaseString;
    id<HexShotEditorDelegate> del = [host delegate];
    if (m == (NSEventModifierFlagCommand | NSEventModifierFlagShift)) {
        if ([ch isEqualToString:@"z"]) { [host redoAction]; return nil; }
        if ([ch isEqualToString:@"s"]) { [del editorDidRequestSaveAs]; return nil; }
        if ([ch isEqualToString:@"="] || [ch isEqualToString:@"+"]) { [host zoomBy:1.25]; return nil; }
    }
    if (m == (NSEventModifierFlagCommand | NSEventModifierFlagOption) && [ch isEqualToString:@"s"]) {
        [del editorDidRequestSaveAs];
        return nil;
    }
    if (m == NSEventModifierFlagCommand) {
        if ([ch isEqualToString:@"z"]) { [host undoAction]; return nil; }
        if ([ch isEqualToString:@"s"]) { [del editorDidRequestSave]; return nil; }
        if ([ch isEqualToString:@"c"]) { [del editorDidRequestCopy]; return nil; }
        if ([ch isEqualToString:@"v"]) return [host pasteImageFromPasteboard] ? nil : e;
        if ([ch isEqualToString:@"w"]) { [win close]; return nil; }
        if ([ch isEqualToString:@"="] || [ch isEqualToString:@"+"]) { [host zoomBy:1.25]; return nil; }
        if ([ch isEqualToString:@"-"]) { [host zoomBy:0.8]; return nil; }
        if ([ch isEqualToString:@"0"]) { [host setZoomMode:SE_ZOOM_FIT zoom:1.0]; return nil; }
        if ([ch isEqualToString:@"1"]) { [host setZoomMode:SE_ZOOM_MANUAL zoom:1.0]; return nil; }
        return e;
    }
    if (m != 0 && m != NSEventModifierFlagShift) return e;
    if (e.keyCode == 49 && m == 0) {
        if (!st->spaceHeld) { st->spaceHeld = YES; [host refreshCursorNow]; }
        return nil;
    }
    if ([e.characters isEqualToString:@"?"]) { [host togglePopup:SE_POPUP_SHORTCUTS]; return nil; }
    if (e.keyCode == 53) { if (!se_handle_escape(host)) [win close]; return nil; }
    if ((e.keyCode == 36 || e.keyCode == 76) && se_handle_return(host)) return nil;
    if (e.keyCode == 51 || e.keyCode == 117) { [host deleteSelected]; return nil; }
    if (ch.length == 1) {
        unichar uc = [ch characterAtIndex:0];
        if (uc >= 'a' && uc <= 'z') {
            const char *p = strchr("vplarhsbtc", (int)uc);
            if (p) { [host pickTool:(SeTool)(p - "vplarhsbtc")]; return nil; }
        }
    }
    return e;
}

#endif // HEX_SHOT_EDITOR_INPUT_H
