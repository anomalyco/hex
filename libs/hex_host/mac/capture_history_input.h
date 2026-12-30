// Capture History v4: model updates, actions, and pointer, scroll, and keyboard handling.
#ifndef HEX_CAPTURE_HISTORY_INPUT_H
#define HEX_CAPTURE_HISTORY_INPUT_H
#import "capture_history_sheets.h"

static void ch_plan(HexChView *v);
static void ch_dirty(HexChView *v);
static void ch_sync(HexChView *v);
static void ch_arm_timer(HexChView *v);
static void ch_focus(HexChView *v, NSTextField *f);
static void ch_unfocus(HexChView *v);

// Pane choices outlive the window, and the app through NSUserDefaults.
static int g_ch_mem_rail = -1, g_ch_mem_insp = -1;
static inline void ch_mem_load(void) {
#ifndef HEX_PARITY_SNAPSHOT
    if (g_ch_mem_rail >= 0) return;
    NSDictionary *d = [NSUserDefaults.standardUserDefaults dictionaryForKey:@"HexCaptureHistoryPanes"];
    if (d) { g_ch_mem_rail = [d[@"rail"] boolValue]; g_ch_mem_insp = [d[@"insp"] boolValue]; }
#endif
}
static inline void ch_remember(HexChView *v) {
    v->panesTouched = YES;
    if (v->snap) return;
    g_ch_mem_rail = v->railOn; g_ch_mem_insp = v->inspOn;
#ifndef HEX_PARITY_SNAPSHOT
    [NSUserDefaults.standardUserDefaults setObject:@{ @"rail": @(v->railOn), @"insp": @(v->inspOn) } forKey:@"HexCaptureHistoryPanes"];
#endif
}
static inline void ch_default_panes(HexChView *v) {
    ch_mem_load();
    BOOL mem = ch_has(v->cfg, CH_CFG_REMEMBER_PANES) && g_ch_mem_rail >= 0;
    v->railOn = mem ? g_ch_mem_rail : ch_has(v->cfg, CH_CFG_DEFAULT_RAIL);
    v->inspOn = mem ? g_ch_mem_insp : ch_has(v->cfg, CH_CFG_DEFAULT_INSPECTOR);
}

// ---- Model ----
static inline void ch_bind_player(HexChView *v) {
    ChItem *it = ch_sel(v);
    BOOL shown = v->expanded || (v->inspOn && v.bounds.size.width >= 680);
    ch_player_load(v->player, shown && ch_can_play(it) ? it : nil);
}
static inline void ch_select(HexChView *v, NSInteger i) {
    if (i < 0 || i >= (NSInteger)v->list.count) { v->selIdx = -1; v->selId = nil; ch_bind_player(v); return; }
    ChItem *it = v->list[i];
    if (![v->selId isEqualToString:it->ident]) {
        v->scroll[CH_SC_INSP] = v->scroll[CH_SC_OCR] = v->scroll[CH_SC_BOX] = 0;
        if (v->expanded && it->kind == CH_ANN && v.bounds.size.width >= 760) v->details = YES;
    }
    v->selIdx = i; v->selId = it->ident;
    ch_bind_player(v);
}
static inline void ch_refilter(HexChView *v) {
    if (v->filter >= ch_filter_count(v->cfg)) v->filter = 0;
    v->terms = ch_terms(v->query);
    BOOL idx = ch_ocr_mode(v->cfg) == CH_OCR_INDEXED, ocr = ch_has(v->cfg, CH_CFG_SAVE_OCR_CAPTURES);
    memset(v->fcount, 0, sizeof v->fcount); memset(v->scount, 0, sizeof v->scount); v->total = 0;
    NSMutableArray *out = [NSMutableArray arrayWithCapacity:v->items.count];
    for (ChItem *it in v->items) {
        if (it->kind == CH_OCR && !ocr) continue;
        v->total++;
        for (int s = 0; s < 4; s++) v->scount[s] += ch_src_match(it, s);
        int m = ch_src_match(it, v->source) ? ch_match(it, v->terms, idx) : 0;
        if (!m) continue;
        v->fcount[0]++; v->fcount[it->kind + 1]++;
        if (v->filter && v->filter != it->kind + 1) continue;
        it->snippet = m == 2 ? ch_snippet(it, v->terms) : @"";
        [out addObject:it];
    }
    NSInteger pa = v->press.arg;
    BOOL moved = pa > 0 && (pa >= (NSInteger)out.count || pa >= (NSInteger)v->list.count || ![((ChItem *)out[pa])->ident isEqualToString:v->list[pa]->ident]);
    if (moved || out.count != v->list.count) v->hover = v->press = (ChHit){ CGRectZero, 0, 0 };
    else if (pa == 0 && v->press.act && out.count && v->list.count && ![((ChItem *)out[0])->ident isEqualToString:v->list[0]->ident]) v->press.act = 0;
    v->list = out; v->days = ch_days(out, ch_wall(v));
    v->tileBuf.length = sizeof(CGRect) * MAX(out.count, 1ul);
    NSInteger back = v->restore ? ch_index(v, v->deletedId) : -1;
    if (back >= 0) { v->restore = NO; v->selId = v->deletedId; }
    NSInteger i = ch_index(v, v->selId);
    if (i < 0 && out.count) i = MIN(MAX(v->selIdx, 0), (NSInteger)out.count - 1); // a removed capture hands over to its neighbour
    if (!out.count) v->expanded = NO;
    ch_select(v, i);
    if ((v->sheet == CH_SHEET_CONFIRM || (v->sheet == CH_SHEET_SEND && v->sendState == CH_SEND_READY)) && !ch_find(v, v->sheetId)) v->sheet = CH_SHEET_NONE;
    if (ch_index(v, v->hoverId) < 0) v->hoverId = nil;
    ch_dirty(v);
}
static inline void ch_set_items(HexChView *v, NSArray<ChItem *> *items) {
    NSMutableDictionary *old = [NSMutableDictionary dictionaryWithCapacity:v->items.count];
    for (ChItem *o in v->items) old[o->ident] = o;
    for (ChItem *it in items) {
        ChItem *o = old[it->ident];
        if (!o || o == it) continue;
        if (o->bytes == it->bytes && o->atMs == it->atMs) {
            it->px = o->px; it->audio = o->audio; it->ocrFailed = o->ocrFailed && it->ocrState == CH_OCR_IDLE;
            if (!it->durMs) it->durMs = o->durMs;
        } else { // the file changed under the same name
            NSString *k = ch_media_path(o);
            [v->media->thumbs removeObjectForKey:k]; [v->media->fulls removeObjectForKey:o->path]; [v->media->fulls removeObjectForKey:k];
            [v->media->probes removeObjectForKey:o->path];
        }
    }
    [v->media->failed removeAllObjects];
    v->items = items ?: @[];
    ch_refilter(v);
}
static inline void ch_set_config(HexChView *v, ChConfig c) {
    int was = ch_theme(v->cfg);
    v->cfg = c;
    if (!v->configured && !v->panesTouched) ch_default_panes(v); // the host sends its config right after opening
    v->configured = YES;
    if (was != ch_theme(c) && v->onTheme) v->onTheme();
    ch_refilter(v);
}
static inline void ch_toast(HexChView *v, int kind, NSString *msg) {
    v->toast = msg; v->toastKind = kind; v->toastEnd = msg.length ? ch_now(v) + CH_TOAST_S : 0;
    ch_arm_timer(v); ch_dirty(v);
}
static inline void ch_close_sheet(HexChView *v) {
    if (v->sheet == CH_SHEET_SEND) ch_unfocus(v);
    v->sheet = CH_SHEET_NONE; v->sheetId = nil; v->hover = (ChHit){ CGRectZero, 0, 0 };
    ch_dirty(v);
}
static inline void ch_apply_state(HexChView *v, uint64_t kind, uint64_t code, NSString *s) {
    double now = ch_now(v);
    switch (kind) {
        case CH_STATE_TOAST: ch_toast(v, (int)code, s); break;
        case CH_STATE_UNDO: {
            double rem = fmin(code / 1000.0, 600);
            if (code && !(v->undoEnd > now && [v->undoName isEqualToString:s] && rem <= v->undoTotal)) v->undoTotal = fmax(rem, CH_UNDO_S);
            v->undoName = s; v->undoEnd = code ? now + rem : 0;
            break;
        }
        case CH_STATE_SESSIONS:
            v->sessions = ch_parse_sessions(s); v->sendState = (int)code; v->sendSel = 0; v->scroll[CH_SC_SHEET] = 0; v->sendMsg = @"";
            if (v->sendState == CH_SEND_READY && !v->sessions.count) v->sendState = CH_SEND_EMPTY;
            break;
        case CH_STATE_SEND:
            v->sendState = (int)code; v->sendMsg = s;
            if (code == CH_SEND_SENT) { if (v->sheet == CH_SHEET_SEND) ch_close_sheet(v); ch_toast(v, 1, s.length ? s : @"Sent to OpenCode"); }
            else if (code == CH_SEND_FAILED && v->sheet != CH_SHEET_SEND) ch_toast(v, 2, s.length ? s : @"Couldn't send capture");
            break;
        case CH_STATE_COPIED:
            if (code == 2) { v->ocrCopiedId = s; v->ocrCopiedEnd = now + CH_COPIED_S; }
            else { v->copiedId = s; v->copiedEnd = now + CH_COPIED_S; }
            break;
        case CH_STATE_OCR_RESULT: {
            NSRange nl = [s rangeOfString:@"\n"];
            ChItem *it = ch_find(v, nl.location == NSNotFound ? s : [s substringToIndex:nl.location]);
            if (!it) return;
            if (code == 2) { it->ocrState = CH_OCR_PENDING; it->ocrFailed = NO; }
            else if (code == 1) { it->ocr = nl.location == NSNotFound ? @"" : [s substringFromIndex:NSMaxRange(nl)]; it->ocrState = CH_OCR_DONE; it->ocrFailed = NO; ch_item_refresh(it); }
            else { it->ocrState = it->ocr.length ? CH_OCR_DONE : CH_OCR_IDLE; it->ocrFailed = YES; }
            ch_refilter(v);
            break;
        }
    }
    ch_arm_timer(v); ch_dirty(v);
}

// ---- Navigation ----
static inline void ch_scroll_to(HexChView *v, CGFloat y, BOOL smooth) {
    ch_plan(v);
    y = fmin(fmax(0, y), v->L.scMax[CH_SC_GRID]);
    v->scrolledAt = ch_now(v);
    if (!smooth || v->snap || !v.window || hg_reduce_motion()) { v->scroll[CH_SC_GRID] = y; v->jumpStart = 0; }
    else { v->jumpFrom = v->scroll[CH_SC_GRID]; v->jumpTo = y; v->jumpStart = ch_now(v); }
    ch_arm_timer(v); ch_dirty(v);
}
static inline void ch_reveal_sel(HexChView *v) {
    ch_plan(v);
    if (v->expanded || v->selIdx < 0) return;
    CGRect r = ch_tiles(v)[v->selIdx];
    CGFloat sc = v->scroll[CH_SC_GRID], top = v->L.top + v->L.headH + 4, bot = v->L.win.height - 16 - CH_CAP_H - r.size.height;
    if (r.origin.y - sc < top) ch_scroll_to(v, r.origin.y - top, NO);
    else if (r.origin.y - sc > bot) ch_scroll_to(v, r.origin.y - bot, NO);
}
static inline void ch_expand(HexChView *v, NSInteger i) {
    if (i < 0 || i >= (NSInteger)v->list.count) return;
    ch_unfocus(v);
    ch_select(v, i);
    v->expanded = YES; v->railForced = NO; v->hoverId = nil; v->hover = (ChHit){ CGRectZero, 0, 0 };
    v->details = v->list[i]->kind == CH_ANN && v.bounds.size.width >= 760;
    v->scroll[CH_SC_INSP] = v->scroll[CH_SC_OCR] = v->scroll[CH_SC_BOX] = 0;
    ch_bind_player(v); ch_dirty(v);
}
static inline void ch_back(HexChView *v) {
    v->expanded = NO; v->hover = (ChHit){ CGRectZero, 0, 0 };
    ch_unfocus(v); ch_bind_player(v); ch_dirty(v); ch_reveal_sel(v);
}
static inline void ch_reset_scroll(HexChView *v) {
    v->scroll[CH_SC_GRID] = 0; v->jumpStart = 0; v->selIdx = 0; v->selId = nil; v->expanded = NO; v->railForced = NO;
    ch_refilter(v);
}
static inline void ch_set_query(HexChView *v, NSString *q) {
    v->query = q ?: @"";
    if (v->field && ![v->field.stringValue isEqualToString:v->query]) v->field.stringValue = v->query;
    BOOL was = v->expanded, forced = v->railForced;
    ch_reset_scroll(v);
    v->expanded = was && v->list.count; v->railForced = forced;
    ch_bind_player(v);
}
// The tile straight above or below, across bursts of uneven length.
static inline NSInteger ch_vstep(HexChView *v, NSInteger i, int dir) {
    CGRect *t = ch_tiles(v), from = t[i];
    NSInteger best = i;
    for (NSInteger k = i + dir; k >= 0 && k < (NSInteger)v->list.count; k += dir) {
        if (t[k].origin.y == from.origin.y) continue;
        if (best != i && t[k].origin.y != t[best].origin.y) break;
        if (best == i || fabs(t[k].origin.x - from.origin.x) < fabs(t[best].origin.x - from.origin.x)) best = k;
    }
    return best;
}
// What a shortcut acts on. With no inspector and no preview open, only the tile under the pointer.
static inline NSInteger ch_target(HexChView *v) { return v->expanded || v->L.insp ? v->selIdx : ch_index(v, v->hoverId); }

// ---- Actions ----
static inline void ch_open_sheet(HexChView *v, int s, NSString *ident) {
    if (v->sheet == s) { ch_close_sheet(v); return; }
    ch_unfocus(v);
    v->sheet = s; v->sheetId = ident; v->scroll[CH_SC_SHEET] = 0; v->hover = (ChHit){ CGRectZero, 0, 0 };
    if (s == CH_SHEET_SEND) {
        v->sendQuery = @""; v->sendMsg = @""; v->sendSel = 0; v->sendField.stringValue = @"";
        if (!v->snap) { v->sendState = CH_SEND_LOADING; v->sessions = @[]; ch_emit(CH_EVT_REQUEST_SESSIONS, @""); }
        ch_dirty(v); ch_sync(v); ch_focus(v, v->sendField);
    }
    ch_dirty(v);
}
static inline void ch_setting(HexChView *v, NSString *key, NSString *val) {
    ch_emit(CH_EVT_SET_SETTING, [NSString stringWithFormat:@"%@=%@", key, val]);
    ch_refilter(v);
}
static inline void ch_toggle_setting(HexChView *v, int i) {
    uint64_t f = CH_SETTINGS[i].flag;
    v->cfg.flags ^= f;
    BOOL on = ch_has(v->cfg, f);
    if (f == CH_CFG_DEFAULT_RAIL) { v->railOn = on; ch_remember(v); }
    if (f == CH_CFG_DEFAULT_INSPECTOR) { v->inspOn = on; ch_remember(v); }
    if (f == CH_CFG_REMEMBER_PANES) ch_remember(v);
    ch_setting(v, CH_SETTINGS[i].key, on ? @"true" : @"false");
}
static inline void ch_delete_now(HexChView *v, NSString *ident) {
    v->deletedId = ident;
    if ([v->player->ident isEqualToString:ident] && v->player->playing) ch_player_toggle(v->player);
    ch_emit(CH_EVT_DELETE, ident);
}
static inline BOOL ch_export(ChItem *it, NSURL *dst) {
    if (it->kind == CH_OCR) return [it->ocr writeToURL:dst atomically:YES encoding:NSUTF8StringEncoding error:nil];
    NSString *to = dst.path.stringByResolvingSymlinksInPath;
    if (!ch_is_file(it->path)) return NO;
    if ([to isEqualToString:it->path.stringByResolvingSymlinksInPath]) return YES;
    NSFileManager *fm = NSFileManager.defaultManager;
    NSString *tmp = [dst.path.stringByDeletingLastPathComponent stringByAppendingPathComponent:[@".hex-" stringByAppendingString:NSUUID.UUID.UUIDString]];
    if (![fm copyItemAtPath:it->path toPath:tmp error:nil]) return NO;
    if (rename(tmp.fileSystemRepresentation, dst.path.fileSystemRepresentation) == 0) return YES;
    [fm removeItemAtPath:tmp error:nil];
    return NO;
}
static inline void ch_save_as(HexChView *v, ChItem *it) {
    if (!ch_can_save(it)) return;
    NSWindow *w = v.window;
    if (!w || v->snap) { ch_emit(CH_EVT_SAVE_AS, it->ident); return; }
    if (w.attachedSheet) return;
    NSSavePanel *sp = [NSSavePanel savePanel];
    UTType *ut = [UTType typeWithFilenameExtension:ch_ext(it)];
    if (ut) sp.allowedContentTypes = @[ ut ];
    sp.nameFieldStringValue = ch_save_name(it); sp.canCreateDirectories = YES;
    pthread_mutex_lock(&g_ch_lock); NSString *dir = g_ch_export_dir; pthread_mutex_unlock(&g_ch_lock);
    BOOL isDir = NO;
    if (dir.length && [NSFileManager.defaultManager fileExistsAtPath:dir isDirectory:&isDir] && isDir) sp.directoryURL = [NSURL fileURLWithPath:dir];
    __weak HexChView *wv = v; uint64_t gen = v->openGen;
    [sp beginSheetModalForWindow:w completionHandler:^(NSModalResponse r) {
        if (r != NSModalResponseOK || !sp.URL.isFileURL) return;
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            BOOL ok = ch_export(it, sp.URL);
            dispatch_async(dispatch_get_main_queue(), ^{
                HexChView *s = wv;
                if (s && s->openGen == gen && ch_gen_now() == gen) ch_toast(s, ok ? 1 : 2, ok ? @"Saved" : @"Couldn't save file");
            });
        });
    }];
}
static inline void ch_act(HexChView *v, ChHit h) {
    NSInteger i = h.arg, n = (NSInteger)v->list.count;
    ChItem *it = i >= 0 && i < n ? v->list[i] : ch_sel(v);
    CGFloat W = v.bounds.size.width;
    switch (h.act) {
        case CH_A_TILE: if (v->L.insp) ch_select(v, i); else ch_expand(v, i); break;
        case CH_A_RAIL:
            ch_unfocus(v);
            if (W < 720) v->railForced = !v->railForced;
            else { v->railOn = !v->railOn; ch_remember(v); }
            break;
        case CH_A_INSP:
            if (v->expanded) { v->details = !v->details; break; }
            if (W < 680) break;
            v->inspOn = !v->inspOn; ch_remember(v); ch_bind_player(v);
            break;
        case CH_A_SEARCH:
            if (v->expanded && !v->L.rail) ch_back(v);
            v->searchFocus = YES; ch_dirty(v); ch_sync(v); ch_focus(v, v->field);
            break;
        case CH_A_CLEAR: ch_unfocus(v); ch_set_query(v, @""); break;
        case CH_A_FILTER: v->filter = (int)i; ch_reset_scroll(v); break;
        case CH_A_SOURCE: v->source = (int)i; ch_reset_scroll(v); break;
        case CH_A_SHOW_ALL: v->filter = v->source = 0; ch_reset_scroll(v); break;
        case CH_A_JUMP:
            if (i >= (NSInteger)v->days.count) break;
            if (v->expanded) { ch_back(v); ch_select(v, (NSInteger)v->days[i]->range.location); }
            v->railForced = NO; ch_plan(v);
            ch_scroll_to(v, v->days[i]->y - v->L.top, YES);
            break;
        case CH_A_SETTINGS: ch_open_sheet(v, CH_SHEET_SETTINGS, nil); break;
        case CH_A_KEYS: ch_open_sheet(v, CH_SHEET_KEYS, nil); break;
        case CH_A_ENABLE: v->cfg.flags |= CH_CFG_HISTORY_ENABLED; ch_setting(v, @"history_enabled", @"true"); break;
        case CH_A_CAPTURE: ch_emit(CH_EVT_TRIGGER_CAPTURE, @""); break;
        case CH_A_UNDO:
            if (v->undoEnd > ch_now(v)) { v->undoEnd = 0; v->restore = v->deletedId != nil; ch_emit(CH_EVT_UNDO, @""); }
            break;
        case CH_A_DISMISS: v->undoEnd = 0; ch_emit(CH_EVT_DISMISS_UNDO, @""); break;
        case CH_A_SCRIM: case CH_A_CLOSE: ch_close_sheet(v); break;
        case CH_A_TOGGLE: ch_toggle_setting(v, (int)i); break;
        case CH_A_OCRMODE:
            v->cfg.flags = (v->cfg.flags & ~CH_CFG_OCR_MODE_MASK) | ((uint64_t)i << CH_CFG_OCR_MODE_SHIFT);
            ch_setting(v, @"ocr_mode", @[ @"off", @"on_demand", @"indexed" ][i]);
            break;
        case CH_A_DAYS: v->cfg.days = (uint64_t)CH_DAYS[i]; ch_setting(v, @"history_days", [@(CH_DAYS[i]) stringValue]); break;
        case CH_A_COMP: ch_close_sheet(v); ch_emit(CH_EVT_OPEN_COMP_SETTINGS, @""); break;
        case CH_A_CONFIRM: { NSString *ident = v->sheetId; ch_close_sheet(v); ch_delete_now(v, ident); break; }
        case CH_A_SEND_INPUT: ch_focus(v, v->sendField); break;
        case CH_A_SEND_ROW: {
            NSArray<ChSession *> *rows = ch_send_rows(v);
            if (i < 0 || i >= (NSInteger)rows.count) break;
            v->sendState = CH_SEND_SENDING; v->sendMsg = @"";
            ch_emit(CH_EVT_SEND_SESSION, [NSString stringWithFormat:@"%@\t%@\t", rows[i]->sid, v->sheetId]);
            break;
        }
        case CH_A_BACK: ch_back(v); break;
        case CH_A_DETAILS: v->details = !v->details; break;
        case CH_A_STEP: ch_select(v, MAX(0, MIN(n - 1, v->selIdx + i))); break;
        case CH_A_VID: ch_player_toggle(v->player); break;
        case CH_A_MUTE: ch_player_audio(v->player, v->player->vol > 0 ? v->player->vol : 0.8, !(v->player->muted || v->player->vol <= 0)); break;
        default: break;
    }
    if (it && h.act >= CH_A_EXPAND && h.act <= CH_A_PREVIEW) switch (h.act) {
        case CH_A_EXPAND: ch_expand(v, ch_index(v, it->ident)); break;
        case CH_A_PREVIEW: if (ch_can_play(it)) ch_player_toggle(v->player); else ch_expand(v, v->selIdx); break;
        case CH_A_COPY: ch_emit(CH_EVT_COPY, it->ident); break;
        case CH_A_COPY_OCR: ch_emit(CH_EVT_COPY_OCR, it->ident); break;
        case CH_A_EXTRACT: it->ocrState = CH_OCR_PENDING; it->ocrFailed = NO; ch_emit(CH_EVT_EXTRACT_OCR, it->ident); break;
        case CH_A_EDIT: if (v->player->playing) ch_player_toggle(v->player); ch_emit(CH_EVT_OPEN_EDIT, it->ident); break;
        case CH_A_PIN: ch_emit(CH_EVT_PIN, it->ident); break;
        case CH_A_REVEAL: ch_emit(CH_EVT_REVEAL, it->ident); break;
        case CH_A_SAVE: ch_save_as(v, it); break;
        case CH_A_SEND:
            v->anchor = h.r;
            if (i >= 0 && v->L.insp) ch_select(v, i);
            ch_open_sheet(v, CH_SHEET_SEND, it->ident);
            break;
        case CH_A_DELETE:
            if (ch_has(v->cfg, CH_CFG_CONFIRM_DELETE)) ch_open_sheet(v, CH_SHEET_CONFIRM, it->ident);
            else ch_delete_now(v, it->ident);
            break;
        case CH_A_PLAY:
            if (v->L.insp && !v->L.inspOverlay) ch_select(v, ch_index(v, it->ident));
            else if (!v->expanded) ch_expand(v, ch_index(v, it->ident));
            if (!v->player->playing) ch_player_toggle(v->player);
            break;
        case CH_A_MORE:
            if (v.window && !v->snap) {
                v->hoverId2 = it->ident; ch_dirty(v);
                [ch_menu(v, it, @selector(chMenu:)) popUpMenuPositioningItem:nil atLocation:NSMakePoint(h.r.origin.x, CGRectGetMaxY(h.r)) inView:v];
                v->hoverId2 = nil;
            }
            break;
        default: break;
    }
    ch_dirty(v);
}
static inline void ch_do(HexChView *v, int act, NSInteger arg) { ch_act(v, (ChHit){ CGRectZero, act, arg }); }

// ---- Pointer ----
static inline NSInteger ch_tile_at(HexChView *v, CGPoint p) {
    for (int i = v->nhits - 1; i >= 0; i--) {
        ChHit h = v->hits[i];
        if (!CGRectContainsPoint(h.r, p)) continue;
        if (h.act == CH_A_TILE) return h.arg;
        if (h.act < CH_A_EXPAND || h.act > CH_A_PREVIEW || h.arg < 0) return -1;
    }
    return -1;
}
static inline void ch_move(HexChView *v, CGPoint p) {
    ch_plan(v);
    NSInteger i = v->expanded || v->sheet ? -1 : ch_tile_at(v, p);
    NSString *hid = i >= 0 ? v->list[i]->ident : nil;
    if (!(hid == v->hoverId || [hid isEqualToString:v->hoverId])) { v->hoverId = hid; ch_dirty(v); ch_plan(v); }
    ChHit h = ch_hit_at(v, p);
    if (!ch_same(v->hover, h.act, h.arg)) { v->hover = h; ch_dirty(v); }
}
static inline void ch_slide(HexChView *v, CGFloat x, BOOL fine) {
    CGRect r = ch_rect_of(v, v->drag, 0);
    if (r.size.width <= 12) return;
    double t = hg_unit((x - r.origin.x - 6) / (r.size.width - 12));
    if (v->drag == CH_A_SEEK) ch_player_seek(v->player, t * v->player->dur, fine);
    else ch_player_audio(v->player, t, t <= 0);
    ch_dirty(v);
}
// NO when the press landed on bare background, where the window may be dragged.
static inline BOOL ch_down(HexChView *v, CGPoint p, NSInteger clicks) {
    ch_move(v, p);
    ChHit h = ch_hit_at(v, p);
    if (h.act != CH_A_SEARCH && h.act != CH_A_SEND_INPUT && h.act != CH_A_SEND_ROW) ch_unfocus(v);
    if (v->L.railOverlay && !v->sheet && !CGRectContainsPoint(v->L.plates[CH_P_RAIL], p)) { v->railForced = NO; ch_dirty(v); return YES; }
    if (h.act == CH_A_NONE) return NO;
    if (clicks > 1) { // the second click of a double click only ever expands
        if (h.act == CH_A_TILE && !v->expanded) ch_expand(v, h.arg);
        return YES;
    }
    v->press = h;
    if (h.act == CH_A_SEEK || h.act == CH_A_VOL) { v->drag = h.act; v->player->scrubbing = YES; ch_slide(v, p.x, NO); }
    else if (h.act == CH_A_SEARCH || h.act == CH_A_SEND_INPUT || (h.act == CH_A_TILE && v->L.insp)) { v->press.act = 0; ch_act(v, h); }
    ch_dirty(v);
    return YES;
}
static inline void ch_up(HexChView *v, CGPoint p) {
    ChHit pr = v->press;
    v->press = (ChHit){ CGRectZero, 0, 0 };
    ch_dirty(v);
    if (v->drag) { ch_slide(v, p.x, YES); v->drag = 0; v->player->scrubbing = NO; return; }
    if (!pr.act) return;
    ch_plan(v);
    if (ch_same(ch_hit_at(v, p), pr.act, pr.arg)) ch_act(v, pr);
    v->hoverId = nil; v->hover = (ChHit){ CGRectZero, 0, 0 };
    if (!v->sheet) ch_move(v, p);
}
static inline BOOL ch_wheel(HexChView *v, CGPoint p, CGFloat dy) {
    ch_plan(v);
    static const int order[] = { CH_SC_SHEET, CH_SC_OCR, CH_SC_BOX, CH_SC_INSP, CH_SC_RAIL, CH_SC_GRID };
    for (int k = 0; k < CH_SC_COUNT; k++) {
        int s = order[k];
        if (v->sheet && s != CH_SC_SHEET) return NO;
        if (!CGRectContainsPoint(v->L.scClip[s], p)) continue;
        BOOL nested = s == CH_SC_OCR || s == CH_SC_BOX;
        if (nested && !v->expanded && !CGRectContainsPoint(v->L.scClip[CH_SC_INSP], p)) continue;
        CGFloat to = fmin(fmax(0, v->scroll[s] + dy), v->L.scMax[s]);
        if (nested && v->L.scMax[s] <= 0) continue;
        if (nested && to == v->scroll[s] && CGRectContainsPoint(v->L.scClip[CH_SC_INSP], p)) continue;
        v->scroll[s] = to;
        if (s == CH_SC_GRID) { v->jumpStart = 0; v->scrolledAt = ch_now(v); ch_arm_timer(v); }
        ch_dirty(v);
        return YES;
    }
    return NO;
}

// ---- Keys ----
static inline BOOL ch_escape(HexChView *v) {
    if (v->sheet) ch_close_sheet(v);
    else if (v->L.railOverlay) { ch_unfocus(v); v->railForced = NO; ch_dirty(v); }
    else if (v->expanded) ch_back(v);
    else if (v->query.length) ch_set_query(v, @"");
    else if (v->onClose) v->onClose();
    return YES;
}
// Chords the window keeps ahead of the app menu. `typing`: a text field has focus.
static inline BOOL ch_chord(HexChView *v, NSString *k, NSEventModifierFlags m, BOOL typing) {
    ch_plan(v);
    m &= NSEventModifierFlagCommand | NSEventModifierFlagShift | NSEventModifierFlagOption | NSEventModifierFlagControl;
    NSEventModifierFlags C = NSEventModifierFlagCommand;
    NSInteger t = ch_target(v);
    if (m == (C | NSEventModifierFlagShift) && [k isEqualToString:@"s"] && !v->sheet) { if (t >= 0) ch_do(v, CH_A_SAVE, t); return YES; }
    if (m == (C | NSEventModifierFlagControl) && [k isEqualToString:@"s"] && !v->sheet) { if (!v->expanded || v.bounds.size.width >= 920) ch_do(v, CH_A_RAIL, 0); return YES; }
    if (m != C) return NO;
    if ([k isEqualToString:@"w"]) { if (v->onClose) v->onClose(); return YES; }
    if ([k isEqualToString:@","]) { ch_do(v, CH_A_SETTINGS, 0); return YES; }
    if ([k isEqualToString:@"f"]) { if (!v->sheet) ch_do(v, CH_A_SEARCH, 0); return YES; }
    if ([k isEqualToString:@"r"]) { if (!v->sheet) ch_emit(CH_EVT_REFRESH, @""); return YES; }
    if (typing || v->sheet) return NO;
    if ([k isEqualToString:@"z"]) { ch_do(v, CH_A_UNDO, 0); return YES; }
    if ([k isEqualToString:@"c"]) { if (t >= 0) ch_do(v, CH_A_COPY, t); return YES; }
    return NO;
}
static inline BOOL ch_key(HexChView *v, unsigned short code, NSString *chars) {
    ch_plan(v);
    if (code == 53) return ch_escape(v);
    BOOL enter = code == 36 || code == 76;
    if ([chars isEqualToString:@"?"]) { if (!v->sheet || v->sheet == CH_SHEET_KEYS) ch_do(v, CH_A_KEYS, 0); return YES; }
    if (v->sheet) {
        if (enter && v->sheet == CH_SHEET_SETTINGS) ch_close_sheet(v);
        else if (enter && v->sheet == CH_SHEET_CONFIRM) ch_do(v, CH_A_CLOSE, 0); // Return never confirms a removal
        return YES;
    }
    NSInteger t = ch_target(v);
    if ([chars isEqualToString:@"/"]) { ch_do(v, CH_A_SEARCH, 0); return YES; }
    if ([chars.lowercaseString isEqualToString:@"i"]) { ch_do(v, CH_A_INSP, 0); return YES; }
    if (code >= 123 && code <= 126) {
        BOOL vert = code >= 125; int dir = code == 123 || code == 126 ? -1 : 1;
        if (!v->list.count) return YES;
        if (v->expanded) { if (!vert) ch_do(v, CH_A_STEP, dir); }
        else if (v->L.insp) { if (vert) ch_select(v, ch_vstep(v, t, dir)); else ch_do(v, CH_A_STEP, dir); ch_reveal_sel(v); }
        else if (vert) ch_scroll_to(v, (v->jumpStart > 0 ? v->jumpTo : v->scroll[CH_SC_GRID]) + dir * (v->L.tileH + CH_CAP_H + CH_GRID_GAP), YES);
        else ch_expand(v, t >= 0 ? t : MAX(v->selIdx, 0)); // no visible selection to move: open the preview instead
        ch_dirty(v);
        return YES;
    }
    if (enter) { if (!v->expanded) ch_expand(v, t >= 0 ? t : v->selIdx); return YES; }
    if (code == 49) {
        if (v->expanded && !ch_can_play(ch_sel(v))) ch_back(v);
        else if (t >= 0 && v->list[t]->kind == CH_REC) { if (v->player->ident) ch_do(v, CH_A_VID, 0); else ch_do(v, CH_A_PLAY, t); }
        else if (!v->expanded) ch_expand(v, t >= 0 ? t : v->selIdx);
        return YES;
    }
    if (code == 51 || code == 117) { if (t >= 0) ch_do(v, CH_A_DELETE, t); return YES; }
    return NO;
}
#endif
