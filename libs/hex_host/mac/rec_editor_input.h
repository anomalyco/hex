// Recording Editor pointer, wheel, drag, popover dispatch, and keyboard input.
// Included by rec_editor_mac.m after the main @implementation; accesses the view's ivars directly.
#ifndef HEX_REC_EDITOR_INPUT_H
#define HEX_REC_EDITOR_INPUT_H

#import "rec_editor_player.h"

// 0 = trim-start handle, 1 = trim-end handle, -1 = neither.
static inline int re_trim_handle_at(const ReLayout *ly, const ReState *st, CGPoint pt) {
    if (st->durationSec <= 0.0 || pt.y < ly->wellTracks.origin.y) return -1;
    double span = re_visible_span(st);
    if (span <= 0.0) return -1;
    BOOL startVis = st->trimStartSec >= st->panSec - 1e-6 && st->trimStartSec <= st->panSec + span + 1e-6;
    BOOL endVis = st->trimEndSec >= st->panSec - 1e-6 && st->trimEndSec <= st->panSec + span + 1e-6;
    CGFloat ax = fmax(ly->wellTracks.origin.x, fmin(CGRectGetMaxX(ly->wellTracks), re_time_to_x(ly, st, st->trimStartSec)));
    CGFloat bx = fmax(ly->wellTracks.origin.x, fmin(CGRectGetMaxX(ly->wellTracks), re_time_to_x(ly, st, st->trimEndSec)));
    CGFloat da = startVis ? fabs(pt.x - ax) : CGFLOAT_MAX;
    CGFloat db = endVis ? fabs(pt.x - bx) : CGFLOAT_MAX;
    CGFloat best = fmin(da, db);
    if (!(best <= RE_HANDLE_REACH)) return -1;
    return (da < db || (da == db && pt.x <= ax)) ? 0 : 1;
}

static inline double re_slider_fraction(CGRect r, CGFloat x) {
    double knob = 14.0;
    double track = fmax(1.0, (double)r.size.width - knob);
    return fmax(0.0, fmin(1.0, ((double)x - ((double)r.origin.x + knob * 0.5)) / track));
}

static inline int re_pop_trigger_tag(int pop) {
    if (pop == RE_POP_AUDIO) return RE_HIT_AUDIO;
    if (pop == RE_POP_LAYERS) return RE_HIT_LAYERS;
    if (pop == RE_POP_SHORTCUTS) return RE_HIT_SHORTCUTS;
    if (pop == RE_POP_SEND) return RE_HIT_SEND;
    return RE_HIT_NONE;
}

@implementation HexRecEditorView (ReInput)
- (BOOL)acceptsFirstMouse:(NSEvent *)event { (void)event; return YES; }
- (void)mouseMoved:(NSEvent *)ev {
    CGPoint pt = [self convertPoint:ev.locationInWindow fromView:nil];
    const ReHit *h = re_hit_test(&_hits, pt);
    int nt = (h && h->enabled) ? h->tag : RE_HIT_NONE;
    BOOL onTl = (_st.openPop == RE_POP_NONE && CGRectContainsPoint(_ly.timeline, pt) && _st.durationSec > 0.0);
    BOOL dirty = (nt != _st.hoverTag || onTl != _st.hoveringTimeline);
    _st.hoverTag = nt; _st.hoveringTimeline = onTl;
    if (onTl) {
        double ht = fmax(_st.trimStartSec, fmin(_st.trimEndSec, re_x_to_time(&_ly, &_st, pt.x)));
        if (fabs(ht - _st.hoverSec) > 0.002) { _st.hoverSec = ht; dirty = YES; }
    }
    NSCursor *cur = nil;
    if (!_st.snapshotMode && self.window && _st.openPop == RE_POP_NONE) {
        CGFloat m = 6.0, w = self.bounds.size.width, hgt = self.bounds.size.height;
        if (pt.x < m || pt.x > w - m) cur = NSCursor.resizeLeftRightCursor;
        else if (pt.y < m || pt.y > hgt - m) cur = NSCursor.resizeUpDownCursor;
    }
    if (!cur) {
        int ck = (h && h->enabled) ? h->cursorKind : 0;
        if (h && h->enabled && h->tag == RE_HIT_TIMELINE) {
            cur = (re_trim_handle_at(&_ly, &_st, pt) >= 0) ? NSCursor.resizeLeftRightCursor : NSCursor.arrowCursor;
        } else {
            cur = (ck == 1 ? NSCursor.pointingHandCursor : ck == 2 ? NSCursor.IBeamCursor : ck == 3 ? NSCursor.resizeLeftRightCursor : NSCursor.arrowCursor);
        }
    }
    [cur set];
    if (dirty) [self redrawAll];
}
- (void)mouseExited:(NSEvent *)ev { (void)ev; _st.hoverTag = RE_HIT_NONE; _st.hoveringTimeline = NO; [self redrawAll]; }
- (void)scrollWheel:(NSEvent *)ev {
    CGPoint pt = [self convertPoint:ev.locationInWindow fromView:nil];
    BOOL sdirty = NO;
    if (re_send_scroll_wheel(&_st, ev, pt, [self filteredSendItems].count, &sdirty)) { if (sdirty) [self redrawAll]; return; }
    if (_st.openPop != RE_POP_NONE && _st.openPop != RE_POP_SEND) return;
    if (_st.zoom <= 1.001 || _st.durationSec <= 0.0) return;
    if (!CGRectContainsPoint(_ly.timeline, pt)) return;
    CGFloat d = fabs(ev.scrollingDeltaX) > fabs(ev.scrollingDeltaY) ? ev.scrollingDeltaX : ev.scrollingDeltaY;
    double span = re_visible_span(&_st);
    _st.panSec = fmax(0.0, fmin(_st.durationSec - span, _st.panSec - (d / fmax(1.0, _ly.trackW)) * span));
    [self redrawAll];
}
- (void)togglePopover:(int)pop {
    if (_st.exporting) return;
    BOOL same = (_st.openPop == pop);
    int prev = _st.openPop;
    _st.openPop = same ? RE_POP_NONE : pop;
    _st.resMenuOpen = NO;
    if (_st.openPop == RE_POP_SEND) [self openSendField]; else [self dismissSendField];
    if (_st.openPop == RE_POP_EXPORT) { _st.expMicOn = _st.micOn; _st.expSysOn = _st.sysOn; }
    if (prev == RE_POP_SEND && _st.openPop != RE_POP_SEND && self.window && !_tearingDown) {
        [self.window makeFirstResponder:self];
    }
    [self redrawAll];
}
- (void)mouseDown:(NSEvent *)ev {
    CGPoint pt = [self convertPoint:ev.locationInWindow fromView:nil];
    if (_st.renaming && !CGRectContainsPoint(_st.renameRect, pt)) [self dismissRename:YES];
    // Borderless edge resize (6pt margin) when no modal open
    if (!_st.snapshotMode && self.window && _st.openPop == RE_POP_NONE) {
        CGFloat m = 6.0, w = self.bounds.size.width, h = self.bounds.size.height;
        int dx = (pt.x < m) ? -1 : ((pt.x > w - m) ? 1 : 0);
        int dy = (pt.y < m) ? -1 : ((pt.y > h - m) ? 1 : 0);
        if (dx != 0 || dy != 0) {
            _dragKind = RE_DRAG_RESIZE; _resizeDx = dx; _resizeDy = dy;
            _dragScreenStart = NSEvent.mouseLocation; _dragWinStart = self.window.frame; return;
        }
    }
    const ReHit *h = re_hit_test(&_hits, pt);
    int tag = h ? h->tag : RE_HIT_NONE;
    if (_st.openPop == RE_POP_EXPORT && _st.resMenuOpen) {
        BOOL onResBtn = (tag == RE_HIT_EXP_RES);
        BOOL onResItem = (tag >= RE_HIT_EXP_RES_ITEM_BASE && tag < RE_HIT_EXP_RES_ITEM_BASE + _st.resCount);
        if (!onResBtn && !onResItem) {
            _st.resMenuOpen = NO;
            [self redrawAll];
            return;
        }
    }
    if (_st.openPop != RE_POP_NONE && tag < RE_HIT_POP_SHELL) {
        if (_st.openPop == RE_POP_EXPORT) return;
        int prevPop = _st.openPop;
        _st.openPop = RE_POP_NONE;
        _st.resMenuOpen = NO;
        [self dismissSendField];
        if (self.window && !_tearingDown) [self.window makeFirstResponder:self];
        int trigger = re_pop_trigger_tag(prevPop);
        if (tag == RE_HIT_NONE || tag == RE_HIT_HEADER_DRAG || (trigger != RE_HIT_NONE && tag == trigger)) {
            [self redrawAll];
            return;
        }
    }
    if (!h || !h->enabled) {
        if (tag == RE_HIT_SCRIM && !_st.exporting) { _st.openPop = RE_POP_NONE; _st.resMenuOpen = NO; [self redrawAll]; }
        return;
    }
    if (tag == RE_HIT_HEADER_DRAG) { _dragKind = RE_DRAG_WINDOW; _dragScreenStart = NSEvent.mouseLocation; _dragWinStart = self.window.frame; return; }
    if (tag == RE_HIT_TIMELINE) {
        _wasPlayingBeforeDrag = _st.playing; if (_st.playing) { [_player pause]; _st.playing = NO; [self syncCamPreview:NO precise:NO]; }
        _st.showGrips = YES;
        int handle = _st.exporting ? -1 : re_trim_handle_at(&_ly, &_st, pt);
        if (handle >= 0) {
            BOOL isStart = (handle == 0);
            _dragKind = isStart ? RE_DRAG_TRIM_START : RE_DRAG_TRIM_END;
            CGFloat hx = re_time_to_x(&_ly, &_st, isStart ? _st.trimStartSec : _st.trimEndSec);
            _dragGrabOffsetX = hx - pt.x;
        } else {
            _dragKind = RE_DRAG_PLAYHEAD; [self seekTo:re_x_to_time(&_ly, &_st, pt.x) precise:NO];
        }
        [self redrawAll]; return;
    }
    if (tag == RE_HIT_ZOOM_SLIDER || tag == RE_HIT_AUDIO_MIC_SLIDER || tag == RE_HIT_AUDIO_SYS_SLIDER) {
        if (_st.exporting && tag != RE_HIT_ZOOM_SLIDER) return;
        _dragKind = (tag == RE_HIT_ZOOM_SLIDER) ? RE_DRAG_ZOOM : (tag == RE_HIT_AUDIO_MIC_SLIDER ? RE_DRAG_MIC : RE_DRAG_SYS);
        [self dragSliderAt:pt.x]; return;
    }
    _st.pressedTag = tag; [self redrawAll];
}
- (void)dragSliderAt:(CGFloat)x {
    if (_dragKind == RE_DRAG_ZOOM && _st.zoomSliderRect.size.width > 1) {
        double f = re_slider_fraction(_st.zoomSliderRect, x);
        [self setZoom:1.0 + f * (RE_MAX_ZOOM - 1.0)];
    } else if (_dragKind == RE_DRAG_MIC && _st.audioMicSliderRect.size.width > 1) {
        if (_st.exporting) return;
        double f = re_slider_fraction(_st.audioMicSliderRect, x);
        _st.micPct = (int)llround(f * 100.0); [self applyAudioMix]; [self redrawAll];
    } else if (_dragKind == RE_DRAG_SYS && _st.audioSysSliderRect.size.width > 1) {
        if (_st.exporting) return;
        double f = re_slider_fraction(_st.audioSysSliderRect, x);
        _st.sysPct = (int)llround(f * 100.0); [self applyAudioMix]; [self redrawAll];
    }
}
- (void)mouseDragged:(NSEvent *)ev {
    if (_dragKind == RE_DRAG_WINDOW && self.window) {
        NSPoint cur = NSEvent.mouseLocation;
        [self.window setFrameOrigin:NSMakePoint(_dragWinStart.origin.x + cur.x - _dragScreenStart.x, _dragWinStart.origin.y + cur.y - _dragScreenStart.y)]; return;
    }
    if (_dragKind == RE_DRAG_RESIZE && self.window) {
        NSPoint cur = NSEvent.mouseLocation;
        CGFloat ddx = cur.x - _dragScreenStart.x, ddy = cur.y - _dragScreenStart.y;
        NSRect f = _dragWinStart;
        if (_resizeDx > 0) f.size.width = fmax(RE_MIN_W, _dragWinStart.size.width + ddx);
        else if (_resizeDx < 0) { CGFloat nw = fmax(RE_MIN_W, _dragWinStart.size.width - ddx); f.origin.x += f.size.width - nw; f.size.width = nw; }
        if (_resizeDy < 0) f.size.height = fmax(RE_MIN_H, _dragWinStart.size.height + ddy);
        else if (_resizeDy > 0) { CGFloat nh = fmax(RE_MIN_H, _dragWinStart.size.height - ddy); f.origin.y += f.size.height - nh; f.size.height = nh; }
        [self.window setFrame:f display:YES]; return;
    }
    CGPoint pt = [self convertPoint:ev.locationInWindow fromView:nil];
    if (_dragKind == RE_DRAG_PLAYHEAD) { [self seekTo:re_x_to_time(&_ly, &_st, pt.x) precise:NO]; [self redrawAll]; }
    else if (_dragKind == RE_DRAG_TRIM_START) {
        if (_st.exporting) return;
        double t = re_x_to_time(&_ly, &_st, pt.x + _dragGrabOffsetX);
        _st.trimStartSec = fmax(0.0, fmin(_st.trimEndSec - RE_MIN_TRIM, t));
        if (_st.playheadSec < _st.trimStartSec) [self seekTo:_st.trimStartSec precise:NO];
        [self redrawAll];
    } else if (_dragKind == RE_DRAG_TRIM_END) {
        if (_st.exporting) return;
        double t = re_x_to_time(&_ly, &_st, pt.x + _dragGrabOffsetX);
        _st.trimEndSec = fmax(_st.trimStartSec + RE_MIN_TRIM, fmin(_st.durationSec, t));
        if (_st.playheadSec > _st.trimEndSec) [self seekTo:_st.trimEndSec precise:NO];
        [self redrawAll];
    } else if (_dragKind == RE_DRAG_ZOOM || _dragKind == RE_DRAG_MIC || _dragKind == RE_DRAG_SYS) {
        [self dragSliderAt:pt.x];
    }
}
- (void)mouseUp:(NSEvent *)ev {
    if (_dragKind != RE_DRAG_NONE) {
        ReDragKind k = _dragKind; _dragKind = RE_DRAG_NONE;
        if (k == RE_DRAG_PLAYHEAD || k == RE_DRAG_TRIM_START || k == RE_DRAG_TRIM_END) {
            [self seekTo:_st.playheadSec precise:YES]; _st.showGrips = NO;
            if (_wasPlayingBeforeDrag) { _st.playing = YES; [_player playImmediatelyAtRate:(float)_st.rate]; [self syncCamPreview:NO precise:NO]; }
            [self redrawAll];
        }
        return;
    }
    int tag = _st.pressedTag; _st.pressedTag = RE_HIT_NONE;
    CGPoint pt = [self convertPoint:ev.locationInWindow fromView:nil];
    const ReHit *h = re_hit_test(&_hits, pt);
    if (tag != RE_HIT_NONE && h && h->tag == tag && h->enabled) [self activateTag:tag];
    [self redrawAll];
}
- (void)activateTag:(int)tag {
    if (tag == RE_HIT_EXP_CANCEL) {
        if (_st.exporting) {
            _exportGen++;
            if (_exportSess) {
                [_exportSess cancelExport];
                _exportSess = nil;
            }
            _st.exporting = NO;
        }
        _st.openPop = RE_POP_NONE;
        _st.resMenuOpen = NO;
        [self redrawAll];
        return;
    }
    if (_st.exporting) return;
    switch (tag) {
        case RE_HIT_CLOSE: if (self.onRequestClose) self.onRequestClose(); return;
        case RE_HIT_FILENAME: [self beginRename]; return;
        case RE_HIT_RESET: [self resetEdits]; return;
        case RE_HIT_AUDIO: [self togglePopover:RE_POP_AUDIO]; return;
        case RE_HIT_LAYERS: [self togglePopover:RE_POP_LAYERS]; return;
        case RE_HIT_SHORTCUTS: [self togglePopover:RE_POP_SHORTCUTS]; return;
        case RE_HIT_SEND: [self togglePopover:RE_POP_SEND]; return;
        case RE_HIT_EXPORT: [self togglePopover:RE_POP_EXPORT]; return;
        case RE_HIT_COPY: [self copyRecordingToPasteboard]; return;
        case RE_HIT_PLAY: [self togglePlay]; return;
        case RE_HIT_LOOP: _st.looping = !_st.looping; return;
        case RE_HIT_PRECISION: _st.precision = !_st.precision; [self syncStageAndFields]; return;
        case RE_HIT_PREV: [self seekTo:_st.playheadSec - 1.0 / fmax(1.0, _st.fps) precise:YES]; return;
        case RE_HIT_NEXT: [self seekTo:_st.playheadSec + 1.0 / fmax(1.0, _st.fps) precise:YES]; return;
        case RE_HIT_ZOOM_IN: [self setZoom:_st.zoom + 1.0]; return;
        case RE_HIT_ZOOM_OUT: [self setZoom:_st.zoom - 1.0]; return;
        case RE_HIT_AUDIO_MIC_ROW: _st.micOn = !_st.micOn; [self applyAudioMix]; return;
        case RE_HIT_AUDIO_SYS_ROW: _st.sysOn = !_st.sysOn; [self applyAudioMix]; return;
        case RE_HIT_EXP_RES: _st.resMenuOpen = !_st.resMenuOpen; return;
        case RE_HIT_EXP_MIC: _st.expMicOn = !_st.expMicOn; return;
        case RE_HIT_EXP_SYS: _st.expSysOn = !_st.expSysOn; return;
        case RE_HIT_EXP_CONFIRM: _st.resMenuOpen = NO; [self promptAndExport]; return;
        default: break;
    }
    if (tag == RE_HIT_SPEED) {
        static const double kR[5] = { 0.25, 0.5, 1.0, 1.5, 2.0 };
        int idx = 2;
        for (int i = 0; i < 5; i++) if (fabs(_st.rate - kR[i]) < 0.05) { idx = i; break; }
        _st.rate = kR[(idx + 1) % 5]; if (_st.playing) { _player.rate = (float)_st.rate; [self syncCamPreview:NO precise:NO]; } return;
    }
    if (tag >= RE_HIT_LAYER_BASE && tag < RE_HIT_LAYER_BASE + 4) {
        BOOL cap[4] = { _st.layers.capCam, _st.layers.capDraw, _st.layers.capClicks, _st.layers.capKeys };
        BOOL *v[4] = { &_st.layers.visCam, &_st.layers.visDraw, &_st.layers.visClicks, &_st.layers.visKeys };
        int li = tag - RE_HIT_LAYER_BASE;
        if (_st.layers.hasSidecar && cap[li]) { *(v[li]) = !*(v[li]); if (li == 0) [self syncCamPreview:YES precise:YES]; }
        return;
    }
    if (tag >= RE_HIT_PREC_FRAME_BASE && tag < RE_HIT_PREC_FRAME_BASE + 7) {
        double fps = fmax(1.0, _st.fps); int ci = (int)llround(_st.playheadSec * fps);
        [self seekTo:(double)(ci + (tag - RE_HIT_PREC_FRAME_BASE) - 3) / fps precise:YES]; return;
    }
    if (tag == RE_HIT_SEND_SEARCH) { if (_sendField) [self.window makeFirstResponder:_sendField]; return; }
    if (tag >= RE_HIT_SEND_ROW_BASE && tag < RE_HIT_SEND_ROW_BASE + RE_SEND_MAX_SESSIONS) {
        NSArray *rows = [self filteredSendItems]; int i = tag - RE_HIT_SEND_ROW_BASE;
        if (i >= 0 && (NSUInteger)i < rows.count) [self runSendAction:rows[(NSUInteger)i][@"id"]]; return;
    }
    if (tag >= RE_HIT_EXP_RES_ITEM_BASE && tag < RE_HIT_EXP_RES_ITEM_BASE + _st.resCount) { _st.expResIdx = tag - RE_HIT_EXP_RES_ITEM_BASE; _st.resMenuOpen = NO; return; }
    if (tag >= RE_HIT_EXP_QUAL_BASE && tag < RE_HIT_EXP_QUAL_BASE + 5) { _st.expQualityIdx = tag - RE_HIT_EXP_QUAL_BASE; return; }
    if (tag == RE_HIT_SCRIM && !_st.exporting) { _st.openPop = RE_POP_NONE; _st.resMenuOpen = NO; return; }
}
- (BOOL)handleKeyEvent:(NSEvent *)ev {
    if (_st.renaming) return NO;
    NSResponder *fr = self.window.firstResponder;
    BOOL sendFocused = (_st.openPop == RE_POP_SEND && _sendField && (fr == _sendField || fr == _sendField.currentEditor));
    if (sendFocused) return NO;
    NSEventModifierFlags m = ev.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
    NSString *ch = ev.charactersIgnoringModifiers.lowercaseString ?: @"";
    unsigned short kc = ev.keyCode;
    if (_st.openPop == RE_POP_SEND) {
        if (kc == 53) {
            _st.openPop = RE_POP_NONE;
            [self dismissSendField];
            if (self.window && !_tearingDown) [self.window makeFirstResponder:self];
            [self redrawAll];
            return YES;
        }
        if ((m & NSEventModifierFlagCommand) && [ch isEqualToString:@"w"]) {
            if (self.onRequestClose) self.onRequestClose();
            return YES;
        }
        return NO;
    }
    if (kc == 53) { // Escape
        if (_st.resMenuOpen) { _st.resMenuOpen = NO; [self redrawAll]; return YES; }
        if (_st.openPop != RE_POP_NONE) { if (!_st.exporting) { _st.openPop = RE_POP_NONE; [self redrawAll]; } return YES; }
        if (self.onRequestClose) self.onRequestClose(); return YES;
    }
    if (m & NSEventModifierFlagCommand) {
        if ([ch isEqualToString:@"w"]) { if (self.onRequestClose) self.onRequestClose(); return YES; }
        BOOL busy = _st.exporting || _st.sending;
        if ([ch isEqualToString:@"c"]) {
            if (!busy) [self copyRecordingToPasteboard];
            return YES;
        }
        if ([ch isEqualToString:@"e"] || [ch isEqualToString:@"s"]) {
            if (!busy) [self togglePopover:RE_POP_EXPORT];
            return YES;
        }
        return NO;
    }
    BOOL isHelp = ([ch isEqualToString:@"?"] || [ev.characters isEqualToString:@"?"]);
    if (_st.openPop == RE_POP_SHORTCUTS && isHelp) {
        _st.openPop = RE_POP_NONE;
        [self redrawAll];
        return YES;
    }
    if (_st.openPop != RE_POP_NONE) return NO;
    if (m & (NSEventModifierFlagOption | NSEventModifierFlagControl)) return NO;
    if (_st.exporting) return NO;
    BOOL shift = (m & NSEventModifierFlagShift) != 0;
    double step = shift ? 1.0 : (1.0 / fmax(1.0, _st.fps));
    if (kc == 49 || [ch isEqualToString:@" "]) { [self togglePlay]; return YES; }
    if ([ch isEqualToString:@"l"]) { _st.looping = !_st.looping; [self redrawAll]; return YES; }
    if ([ch isEqualToString:@"p"]) { _st.precision = !_st.precision; [self syncStageAndFields]; [self redrawAll]; return YES; }
    if ([ch isEqualToString:@"r"]) { [self resetEdits]; return YES; }
    if (isHelp) { [self togglePopover:RE_POP_SHORTCUTS]; return YES; }
    if ([ch isEqualToString:@"i"]) {
        if (_st.playing) { [_player pause]; _st.playing = NO; }
        _st.playheadSec = fmax(_st.trimStartSec, fmin(_st.trimEndSec, _st.playheadSec));
        _st.trimStartSec = fmax(0.0, fmin(_st.trimEndSec - RE_MIN_TRIM, _st.playheadSec));
        _st.playheadSec = fmax(_st.trimStartSec, fmin(_st.trimEndSec, _st.playheadSec));
        [self syncCamPreview:NO precise:YES];
        [self redrawAll];
        return YES;
    }
    if ([ch isEqualToString:@"o"]) {
        if (_st.playing) { [_player pause]; _st.playing = NO; }
        _st.playheadSec = fmax(_st.trimStartSec, fmin(_st.trimEndSec, _st.playheadSec));
        _st.trimEndSec = fmax(_st.trimStartSec + RE_MIN_TRIM, fmin(_st.durationSec, _st.playheadSec));
        _st.playheadSec = fmax(_st.trimStartSec, fmin(_st.trimEndSec, _st.playheadSec));
        [self syncCamPreview:NO precise:YES];
        [self redrawAll];
        return YES;
    }
    if (kc == 123 || [ch isEqualToString:@","]) { [self seekTo:_st.playheadSec - step precise:!ev.isARepeat]; [self redrawAll]; return YES; }
    if (kc == 124 || [ch isEqualToString:@"."]) { [self seekTo:_st.playheadSec + step precise:!ev.isARepeat]; [self redrawAll]; return YES; }
    return NO;
}
@end

#endif // HEX_REC_EDITOR_INPUT_H
