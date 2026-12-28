// The "Send to" list the Annotate island opens into: the same glass, grown downward under its own header.
//   - A search field, "Suggested" and "Recent" sessions, and a switch that makes the choice stick.
//   - Search field and rows sit AC_INSET in from the glass with radius AC_CHIP_R, so the last one nests in
//     its bottom corners exactly as the buttons nest in the pill.
//   - Everything written starts on one spine, AC_SPINE; what follows the search icon starts at AC_SPINE_TEXT.
//
// sessions_tsv format (backward-compatible with 2/3-col rows):
//   Optional header line(s): "#meta\tscope=<label>\tundo_ms=<ms>\talways=<0|1|2>\n"
//   Session rows:            "id\ttitle\tdirectory[\tsuggested(0|1)\treason]\n"
//   (Header lines do not advance the 0-based session row index.)
#ifndef HEX_ANNOT_SEND_PICKER_H
#define HEX_ANNOT_SEND_PICKER_H

#import "annot_capsule_draw.h"
#include <stdint.h>

static const CGFloat AC_SHEET_W = 400.0;                 // the least the island opens to
static const CGFloat AC_FIELD_H = 32.0, AC_ROW_H = 36.0; // the field starts where the header ends, AC_INSET under its buttons
static const CGFloat AC_FIELD_GAP = 4.0, AC_HEADER_H = 26.0, AC_FOOT_GAP = 13.0;
static const CGFloat AC_SPINE = 19.0, AC_SPINE_TEXT = 41.0, AC_KEY = 20.0;
static const CGFloat AC_SWITCH_W = 34.0, AC_SWITCH_H = 20.0; // as tall as the keycap, so both end on one line
static const double AC_CARET_HALF = 0.53, AC_CARET_REST = 60.0; // blink half-period; solid after a minute
#define AC_MAX_SESSIONS 500
#define AC_MAX_VISIBLE_ROWS 7
#define AC_MAX_ALWAYS_SCOPES 16
#define AC_MAX_ALWAYS_DESTS 4

enum { AC_SK_NONE = 0, AC_SK_SITE = 1, AC_SK_FOLDER = 2, AC_SK_APP = 3 };
enum { AC_DK_SESSION = 0, AC_DK_PROJECT = 1 };

enum {
    AC_HIT_NONE = 0, AC_HIT_PEN = 1, AC_HIT_STOP = 2, AC_HIT_X = 3, AC_HIT_DISCARD = 4, AC_HIT_KEEP = 5,
    AC_HIT_THUMB = 6, AC_HIT_COPY = 7, AC_HIT_SEND = 8, AC_HIT_CHEVRON = 9, AC_HIT_DISMISS = 10,
    AC_HIT_ALWAYS_POST = 11, AC_HIT_UNDO = 12, AC_HIT_ALWAYS_TOGGLE = 13, AC_HIT_SEARCH = 14,
    AC_HIT_ALWAYS_LEFT = 15, AC_HIT_ALWAYS_SAVE = 16,
    AC_HIT_ALWAYS_SCOPE = 20, // 20..35 (scope_idx < 16)
    AC_HIT_ALWAYS_DEST = 40,  // 40..43 (dest_idx < 4)
    AC_HIT_PILL_BG = 50, AC_HIT_DROP_BG = 51, AC_HIT_ROW = 100,
};
static inline int ac_parse_scope_kind(NSString *s) {
    if ([s isEqualToString:@"site"]) return AC_SK_SITE;
    if ([s isEqualToString:@"folder"]) return AC_SK_FOLDER;
    if ([s isEqualToString:@"app"]) return AC_SK_APP;
    return AC_SK_NONE;
}
static inline int ac_scope_glyph(int kind, NSString *scope) {
    if (kind == AC_SK_SITE) return AC_G_GLOBE;
    if (kind == AC_SK_FOLDER) return AC_G_FOLDER;
    if (kind == AC_SK_APP) return AC_G_APP;
    if (scope.length > 0 && ([scope containsString:@"."] || [scope containsString:@":"])) return AC_G_GLOBE;
    return AC_G_APP;
}
// ---- Parsed session row & metadata ----
@interface HexAnnotSessionRow : NSObject {
@public
    NSString *sid;
    NSString *title;
    NSString *dir;
    NSString *reason;
    BOOL suggested;
    uint64_t origIndex;
}
@end
@implementation HexAnnotSessionRow @end

@interface HexAnnotScopeRow : NSObject {
@public
    int kind; // AC_SK_*
    NSString *label;
    NSString *detail;
    NSString *bundleId;
    BOOL isDefault;
}
@end
@implementation HexAnnotScopeRow @end

@interface HexAnnotDestRow : NSObject {
@public
    int kind; // AC_DK_*
    NSString *label;
    NSString *detail;
    BOOL isDefault;
}
@end
@implementation HexAnnotDestRow @end

@interface HexAnnotParsedSessions : NSObject {
@public
    NSMutableArray<HexAnnotSessionRow *> *rows;
    NSMutableArray<HexAnnotScopeRow *> *scopes;
    NSMutableArray<HexAnnotDestRow *> *dests;
    NSString *scope;
    int scopeKind;
    uint64_t undoMs;
    NSInteger alwaysState; // 0 = hidden/no scope, 1 = offer "Always…", 2 = saved "Always ✓"
    NSInteger savedScope, savedDest;
}
@end
@implementation HexAnnotParsedSessions
- (instancetype)init {
    self = [super init];
    if (self) {
        rows = [NSMutableArray array];
        scopes = [NSMutableArray array];
        dests = [NSMutableArray array];
        scope = @"";
    }
    return self;
}
@end

static inline NSString *ac_trim_ws(NSString *s) {
    if (!s || s.length == 0) return @"";
    NSCharacterSet *ws = [NSCharacterSet characterSetWithCharactersInString:@" \t\r"];
    return [s stringByTrimmingCharactersInSet:ws];
}

static inline HexAnnotParsedSessions *annot_parse_sessions_tsv(NSString *tsv) {
    HexAnnotParsedSessions *out = [[HexAnnotParsedSessions alloc] init];
    if (tsv.length == 0) return out;
    NSArray<NSString *> *lines = [tsv componentsSeparatedByString:@"\n"];
    NSUInteger count = lines.count;
    if (count > 0 && lines[count - 1].length == 0) count--;
    uint64_t rowIdx = 0;
    for (NSUInteger i = 0; i < count; i++) {
        NSString *line = lines[i];
        if (line.length > 0 && [line characterAtIndex:line.length - 1] == '\r') {
            line = [line substringToIndex:line.length - 1];
        }
        if (line.length == 0) { rowIdx++; continue; }
        if ([line hasPrefix:@"#meta\t"]) {
            NSArray<NSString *> *kvs = [line componentsSeparatedByString:@"\t"];
            for (NSUInteger k = 1; k < kvs.count; k++) {
                NSString *kv = kvs[k];
                if ([kv hasPrefix:@"scope="]) {
                    out->scope = ac_trim_ws([kv substringFromIndex:6]);
                } else if ([kv hasPrefix:@"undo_ms="]) {
                    long long v = [[kv substringFromIndex:8] longLongValue];
                    out->undoMs = v > 0 ? (uint64_t)MIN(v, 300000LL) : 0;
                } else if ([kv hasPrefix:@"scope_kind="]) {
                    out->scopeKind = ac_parse_scope_kind(ac_trim_ws([kv substringFromIndex:11]));
                } else if ([kv hasPrefix:@"always="]) {
                    NSInteger a = [[kv substringFromIndex:7] integerValue];
                    out->alwaysState = (a >= 0 && a <= 2) ? a : 0;
                } else if ([kv hasPrefix:@"saved_scope="]) {
                    NSInteger v = [[kv substringFromIndex:12] integerValue];
                    out->savedScope = (v >= 0 && v < AC_MAX_ALWAYS_SCOPES) ? v : 0;
                } else if ([kv hasPrefix:@"saved_dest="]) {
                    NSInteger v = [[kv substringFromIndex:11] integerValue];
                    out->savedDest = (v >= 0 && v < AC_MAX_ALWAYS_DESTS) ? v : 0;
                }
            }
            continue;
        }
        if ([line hasPrefix:@"#scope\t"]) {
            if (out->scopes.count < AC_MAX_ALWAYS_SCOPES) {
                NSArray<NSString *> *cols = [line componentsSeparatedByString:@"\t"];
                if (cols.count >= 3) {
                    NSString *lbl = ac_trim_ws(cols[2]);
                    if (lbl.length > 0) {
                        HexAnnotScopeRow *sr = [[HexAnnotScopeRow alloc] init];
                        int sk = ac_parse_scope_kind(ac_trim_ws(cols[1]));
                        sr->kind = sk == AC_SK_NONE ? AC_SK_APP : sk;
                        sr->label = lbl;
                        sr->detail = cols.count >= 4 ? ac_trim_ws(cols[3]) : @"";
                        sr->bundleId = cols.count >= 5 ? ac_trim_ws(cols[4]) : @"";
                        sr->isDefault = cols.count >= 6 && [ac_trim_ws(cols[5]) isEqualToString:@"1"];
                        [out->scopes addObject:sr];
                    }
                }
            }
            continue;
        }
        if ([line hasPrefix:@"#dest\t"]) {
            if (out->dests.count < AC_MAX_ALWAYS_DESTS) {
                NSArray<NSString *> *cols = [line componentsSeparatedByString:@"\t"];
                if (cols.count >= 3) {
                    NSString *lbl = ac_trim_ws(cols[2]);
                    if (lbl.length > 0) {
                        HexAnnotDestRow *dr = [[HexAnnotDestRow alloc] init];
                        dr->kind = [ac_trim_ws(cols[1]) isEqualToString:@"project"] ? AC_DK_PROJECT : AC_DK_SESSION;
                        dr->label = lbl;
                        dr->detail = cols.count >= 4 ? ac_trim_ws(cols[3]) : @"";
                        dr->isDefault = cols.count >= 5 && [ac_trim_ws(cols[4]) isEqualToString:@"1"];
                        [out->dests addObject:dr];
                    }
                }
            }
            continue;
        }
        uint64_t curIdx = rowIdx++;
        if (out->rows.count >= AC_MAX_SESSIONS) continue;
        NSArray<NSString *> *cols = [line componentsSeparatedByString:@"\t"];
        NSString *sid = @"", *t = @"", *d = @"", *why = @"";
        BOOL sug = NO;
        if (cols.count >= 3) {
            sid = ac_trim_ws(cols[0]);
            t = ac_trim_ws(cols[1]);
            d = ac_trim_ws(cols[2]);
            if (t.length == 0) t = sid.length > 0 ? sid : (d.lastPathComponent ?: @"");
            if (cols.count >= 4) sug = [ac_trim_ws(cols[3]) isEqualToString:@"1"];
            if (cols.count >= 5) why = ac_trim_ws(cols[4]);
        } else {
            t = ac_trim_ws(cols.firstObject);
            d = cols.count > 1 ? ac_trim_ws(cols[1]) : @"";
        }
        if (t.length == 0) continue;
        HexAnnotSessionRow *r = [[HexAnnotSessionRow alloc] init];
        r->sid = sid;
        r->title = t;
        r->dir = d;
        r->reason = why;
        r->suggested = sug;
        r->origIndex = curIdx;
        [out->rows addObject:r];
    }
    return out;
}

// ---- Picker state, filtering, springs and layout ----
typedef struct {
    NSInteger kind; // 0 = header, 1 = row, 2 = empty
    NSInteger filteredIdx;
    BOOL isSuggestedHeader;
    NSRect rect; // from the sheet's left edge, and down from the header's bottom
} AcPickerSlot;

#define AC_MAX_PICKER_SLOTS (AC_MAX_VISIBLE_ROWS + 3)

@interface HexAnnotPickerState : NSObject {
@public
    NSArray<HexAnnotSessionRow *> *all;
    NSMutableArray<HexAnnotSessionRow *> *filtered;
    NSString *query;
    NSString *lastQuery;
    NSString *scope;
    int scopeKind;
    NSInteger selected;   // index into `filtered`
    NSInteger scrollTop;  // first visible index in `filtered`
    BOOL alwaysChecked;
    BOOL shiftHeld;
    HgTrack open;         // how present the list is, from dissolved to crisp
    HgTrack turn;         // the chevron, 1 pointing up
    HgTrack tick;         // the "Always" switch
    double wait;          // seconds before the list starts to appear: the glass goes first
    double caretOriginSec;
    AcPickerSlot slots[AC_MAX_PICKER_SLOTS];
    NSInteger slotN;
    NSRect searchR, alwaysR;
    CGFloat cachedH;
}
- (void)resetForOpen;
- (void)refilter;
- (void)moveSelection:(NSInteger)delta;
- (HexAnnotSessionRow *)selectedRow;
- (BOOL)stepBy:(double)dt reduced:(BOOL)reduced;
- (BOOL)caretOnAt:(double)nowSec;
- (CGFloat)layoutForWidth:(CGFloat)w;
- (NSInteger)hitLocal:(NSPoint)lp height:(CGFloat)h;
- (BOOL)handleKeyCode:(unsigned short)code chars:(NSString *)chars mods:(NSEventModifierFlags)mods
             outClose:(BOOL *)outClose outSend:(BOOL *)outSend outRemember:(BOOL *)outRemember;
@end

@implementation HexAnnotPickerState
- (instancetype)init {
    self = [super init];
    if (self) {
        all = @[];
        filtered = [NSMutableArray array];
        query = @"";
        lastQuery = @"";
        scope = @"";
    }
    return self;
}
- (void)resetForOpen {
    query = @"";
    lastQuery = @"";
    selected = 0;
    scrollTop = 0;
    alwaysChecked = NO;
    shiftHeld = NO;
    if (open.x == 0.0) tick = hg_at(0.0);
    wait = open.x == 0.0 ? AC_WAIT : 0.0; // opened again while it folds up, it turns around at once
    caretOriginSec = CACurrentMediaTime();
    [self refilter];
}
- (void)refilter {
    NSString *curQ = query ?: @"";
    if (![curQ isEqualToString:lastQuery ?: @""]) {
        lastQuery = [curQ copy];
        selected = 0;
        scrollTop = 0;
    }
    [filtered removeAllObjects];
    NSMutableArray<NSString *> *tokens = nil;
    if (curQ.length > 0) {
        for (NSString *t in [curQ componentsSeparatedByCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]]) {
            if (t.length == 0) continue;
            if (!tokens) tokens = [NSMutableArray array];
            [tokens addObject:t];
        }
    }
    NSMutableArray<HexAnnotSessionRow *> *sug = [NSMutableArray array];
    NSMutableArray<HexAnnotSessionRow *> *rec = [NSMutableArray array];
    for (HexAnnotSessionRow *r in all) {
        BOOL hit = YES;
        for (NSString *tok in tokens) {
            if ([r->title rangeOfString:tok options:NSCaseInsensitiveSearch].location == NSNotFound &&
                [r->dir rangeOfString:tok options:NSCaseInsensitiveSearch].location == NSNotFound &&
                [r->reason rangeOfString:tok options:NSCaseInsensitiveSearch].location == NSNotFound &&
                [r->sid rangeOfString:tok options:NSCaseInsensitiveSearch].location == NSNotFound) {
                hit = NO;
                break;
            }
        }
        if (!hit) continue;
        if (r->suggested) [sug addObject:r];
        else [rec addObject:r];
    }
    [filtered addObjectsFromArray:sug];
    [filtered addObjectsFromArray:rec];
    if (filtered.count == 0) {
        selected = 0;
        scrollTop = 0;
    } else {
        NSInteger n = (NSInteger)filtered.count;
        if (selected >= n) selected = n - 1;
        if (selected < 0) selected = 0;
        NSInteger maxTop = MAX(0, n - AC_MAX_VISIBLE_ROWS);
        if (scrollTop > maxTop) scrollTop = maxTop;
        if (scrollTop < 0) scrollTop = 0;
        if (selected < scrollTop) scrollTop = selected;
        if (selected >= scrollTop + AC_MAX_VISIBLE_ROWS) scrollTop = selected - AC_MAX_VISIBLE_ROWS + 1;
    }
}
- (void)moveSelection:(NSInteger)delta {
    NSInteger n = (NSInteger)filtered.count;
    if (n <= 0) { selected = 0; scrollTop = 0; return; }
    selected = (selected + delta) % n;
    if (selected < 0) selected += n;
    if (selected < scrollTop) scrollTop = selected;
    if (selected >= scrollTop + AC_MAX_VISIBLE_ROWS) scrollTop = selected - AC_MAX_VISIBLE_ROWS + 1;
}
- (HexAnnotSessionRow *)selectedRow {
    if (selected < 0 || selected >= (NSInteger)filtered.count) return nil;
    return filtered[(NSUInteger)selected];
}
- (BOOL)stepBy:(double)dt reduced:(BOOL)reduced {
    if (reduced) { turn = hg_at(turn.to); wait = 0.0; }
    BOOL mv = hg_step(&turn, AC_C_SHELL, dt, 0.004);
    tick.to = (alwaysChecked || shiftHeld) ? 1.0 : 0.0;
    mv |= hg_step(&tick, AC_C_SWAP, dt, 0.004);
    if (open.to > open.x && wait > 0.0) { wait -= dt; return YES; }
    return hg_step_two(&open, reduced ? AC_C_REDUCED : AC_C_IN, reduced ? AC_C_REDUCED : AC_C_OUT, dt, 0.004) || mv;
}
- (BOOL)caretOnAt:(double)nowSec {
    double since = fmax(0.0, nowSec - caretOriginSec);
    return since >= AC_CARET_REST || fmod(since, 2.0 * AC_CARET_HALF) < AC_CARET_HALF;
}
- (CGFloat)layoutForWidth:(CGFloat)w {
    slotN = 0;
    CGFloat innerW = w - 2.0 * AC_INSET, y = AC_FIELD_H + AC_FIELD_GAP;
    searchR = NSMakeRect(AC_INSET, 0.0, innerW, AC_FIELD_H);
    NSInteger total = (NSInteger)filtered.count;
    if (total == 0) {
        slots[slotN++] = (AcPickerSlot){ 2, -1, NO, NSMakeRect(AC_INSET, y, innerW, AC_ROW_H) };
        y += AC_ROW_H;
    } else {
        NSInteger end = MIN(total, scrollTop + AC_MAX_VISIBLE_ROWS);
        int lastSec = -1; // 1 = suggested, 0 = recent
        for (NSInteger i = scrollTop; i < end && slotN < AC_MAX_PICKER_SLOTS; i++) {
            int sec = filtered[(NSUInteger)i]->suggested ? 1 : 0;
            if (sec != lastSec) {
                slots[slotN++] = (AcPickerSlot){ 0, -1, sec == 1, NSMakeRect(AC_INSET, y, innerW, AC_HEADER_H) };
                y += AC_HEADER_H;
                lastSec = sec;
            }
            if (slotN < AC_MAX_PICKER_SLOTS) {
                slots[slotN++] = (AcPickerSlot){ 1, i, NO, NSMakeRect(AC_INSET, y, innerW, AC_ROW_H) };
                y += AC_ROW_H;
            }
        }
    }
    alwaysR = NSZeroRect;
    if (scope.length > 0) {
        alwaysR = NSMakeRect(AC_INSET, y + AC_FOOT_GAP, innerW, AC_ROW_H);
        y = NSMaxY(alwaysR);
    }
    cachedH = y + AC_INSET;
    return cachedH;
}
// `h` is how tall the list is on screen: the switch hangs from its bottom edge while that springs.
- (NSInteger)hitLocal:(NSPoint)lp height:(CGFloat)h {
    if (NSPointInRect(lp, searchR)) return AC_HIT_SEARCH;
    if (alwaysR.size.height > 0.0 && NSPointInRect(NSMakePoint(lp.x, lp.y - (h - cachedH)), alwaysR)) return AC_HIT_ALWAYS_TOGGLE;
    for (NSInteger i = 0; i < slotN; i++) {
        if (slots[i].kind == 1 && NSPointInRect(lp, slots[i].rect)) return AC_HIT_ROW + slots[i].filteredIdx;
    }
    return AC_HIT_DROP_BG;
}
- (BOOL)handleKeyCode:(unsigned short)code chars:(NSString *)chars mods:(NSEventModifierFlags)mods
             outClose:(BOOL *)outClose outSend:(BOOL *)outSend outRemember:(BOOL *)outRemember {
    *outClose = NO; *outSend = NO; *outRemember = NO;
    BOOL cmd = (mods & NSEventModifierFlagCommand) != 0;
    BOOL ctrl = (mods & NSEventModifierFlagControl) != 0;
    BOOL opt = (mods & NSEventModifierFlagOption) != 0;
    BOOL shift = (mods & NSEventModifierFlagShift) != 0;
    shiftHeld = shift;
    if (code == 53) { *outClose = YES; return YES; } // Esc
    if (code == 126) { [self moveSelection:-1]; return YES; } // Up
    if (code == 125) { [self moveSelection:1]; return YES; }  // Down
    if (code == 36 || code == 76) { // Return / Keypad Enter
        if ([self selectedRow] != nil) {
            *outSend = YES;
            *outRemember = (shift || alwaysChecked);
        }
        return YES;
    }
    if (code == 51) { // Backspace
        if (query.length > 0) {
            if (cmd) {
                query = @"";
            } else if (opt) {
                NSUInteger i = query.length;
                while (i > 0 && [query characterAtIndex:i - 1] == ' ') i--;
                while (i > 0 && [query characterAtIndex:i - 1] != ' ') i--;
                query = [query substringToIndex:i];
            } else {
                NSRange rg = [query rangeOfComposedCharacterSequenceAtIndex:query.length - 1];
                query = [query substringToIndex:rg.location];
            }
            selected = 0;
            scrollTop = 0;
            caretOriginSec = CACurrentMediaTime();
            [self refilter];
        }
        return YES;
    }
    if (cmd && [[chars lowercaseString] isEqualToString:@"a"]) {
        query = @"";
        selected = 0;
        scrollTop = 0;
        caretOriginSec = CACurrentMediaTime();
        [self refilter];
        return YES;
    }
    if (cmd || ctrl || chars.length == 0) return NO;
    NSMutableString *clean = [NSMutableString string];
    for (NSUInteger i = 0; i < chars.length; i++) {
        unichar ch = [chars characterAtIndex:i];
        if (ch < 0x20 || ch == 0x7F || (ch >= 0xF700 && ch <= 0xF8FF)) continue;
        [clean appendFormat:@"%C", ch];
    }
    if (clean.length == 0) return NO;
    if (query.length + clean.length <= 120) {
        query = [query stringByAppendingString:clean];
        selected = 0;
        scrollTop = 0;
        caretOriginSec = CACurrentMediaTime();
        [self refilter];
    }
    return YES;
}
@end

// ---- Drawing: the origin is the sheet's left edge, where the header ends ----
static inline void ac_draw_keycap(CGContextRef ctx, CGRect r, BOOL shift, CGFloat lit) {
    hg_fill(ctx, r, AC_CHIP_R - 8.0, hg_mix(0xFFFFFF, 0.14, HG_GREEN, 0.24, lit));
    NSColor *ink = hg_mix(0xFFFFFF, 0.80, HG_GREEN, 1.0, lit);
    CGFloat cx = CGRectGetMidX(r), cy = CGRectGetMidY(r);
    if (shift) ac_icon(ctx, AC_G_SHIFT, cx - 6.5, cy, 9.0, NSFontWeightMedium, ink);
    ac_icon(ctx, AC_G_RETURN, shift ? cx + 6.5 : cx, cy, 9.0, NSFontWeightMedium, ink);
}
static inline void ac_draw_picker_search(CGContextRef ctx, HexAnnotPickerState *pk, double nowSec) {
    NSRect r = pk->searchR;
    CGFloat mid = NSMidY(r), room = NSMaxX(r) - AC_CHIP_R - AC_SPINE_TEXT;
    hg_fill(ctx, r, AC_CHIP_R, hg_black(0.26));
    ac_icon(ctx, AC_G_SEARCH, AC_SPINE + 6.0, mid, 12.0, NSFontWeightMedium, hg_white(HG_INK_2));
    CGFloat caret = AC_SPINE_TEXT;
    if (pk->query.length > 0) {
        hg_text(ctx, pk->query, HG_F_BODY, AC_SPINE_TEXT, mid, room, -1, hg_white(HG_INK));
        caret = ac_snap(AC_SPINE_TEXT + MIN(hg_line_w(hg_line(pk->query, HG_F_BODY)), room) + 1.0);
    } else {
        // The caret keeps its own 1.5 pt, then 2 pt of air, before the hint starts.
        hg_text(ctx, @"Search sessions\u2026", HG_F_LEAD, AC_SPINE_TEXT + 3.5, mid, room - 3.5, -1, hg_white(0.58));
    }
    if ([pk caretOnAt:nowSec]) hg_fill(ctx, CGRectMake(caret, mid - 8.0, 1.5, 16.0), 0.75, hg_white(0.92));
}
static inline void ac_draw_picker_row(CGContextRef ctx, HexAnnotPickerState *pk, AcPickerSlot sl, NSInteger hover, NSInteger pressed) {
    HexAnnotSessionRow *row = pk->filtered[(NSUInteger)sl.filteredIdx];
    NSRect r = sl.rect;
    NSInteger h = AC_HIT_ROW + sl.filteredIdx;
    CGFloat mid = NSMidY(r), right = NSMaxX(r) - (AC_SPINE - AC_INSET), lit = hg_unit(pk->tick.x);
    BOOL on = sl.filteredIdx == pk->selected, always = pk->alwaysChecked || pk->shiftHeld;
    hg_draw_control(ctx, r, AC_CHIP_R, HG_QUIET, (HgTouch){ hover == h && !on, pressed == h, on }, YES);
    NSString *why = row->reason.length > 0 ? row->reason : (row->dir.length > 0 ? row->dir.lastPathComponent : @"");
    if (on) {
        CGFloat side = (AC_ROW_H - AC_KEY) * 0.5, w = always ? 33.0 : AC_KEY; // as far from the row's end as from its edges
        ac_draw_keycap(ctx, CGRectMake(NSMaxX(r) - side - w, mid - AC_KEY * 0.5, w, AC_KEY), always, lit);
        right = NSMaxX(r) - side - w - 9.0;
        if (always) why = @"Always";
    }
    CGFloat span = right - AC_SPINE, trail = 0.0;
    if (why.length > 0) {
        CGFloat most = MAX(span * 0.32, span - hg_text_w(row->title, HG_F_BODY) - 14.0);
        trail = MIN(hg_text_w(why, HG_F_SMALL), MIN(most, span * 0.45));
        hg_text(ctx, why, HG_F_SMALL, right - trail, mid, trail, 1, on && always ? hg_mix(0xFFFFFF, HG_INK_2, HG_GREEN, 1.0, lit) : hg_white(on ? 0.66 : 0.52));
    }
    hg_text(ctx, row->title, on ? HG_F_BODY : HG_F_LEAD, AC_SPINE, mid, span - (trail > 0.0 ? trail + 14.0 : 0.0), -1, hg_white(on ? 1.0 : 0.88));
}
static inline void ac_draw_picker_always(CGContextRef ctx, HexAnnotPickerState *pk, NSInteger hover, NSInteger pressed) {
    NSRect r = pk->alwaysR;
    CGFloat mid = NSMidY(r), on = hg_unit(pk->tick.x), side = (AC_ROW_H - AC_SWITCH_H) * 0.5;
    hg_draw_control(ctx, r, AC_CHIP_R, HG_QUIET, (HgTouch){ hover == AC_HIT_ALWAYS_TOGGLE, pressed == AC_HIT_ALWAYS_TOGGLE, 0.0 }, YES);
    CGRect track = CGRectMake(NSMaxX(r) - side - AC_SWITCH_W, mid - AC_SWITCH_H * 0.5, AC_SWITCH_W, AC_SWITCH_H);
    hg_draw_switch(ctx, track, on, YES);
    int g = ac_scope_glyph(pk->scopeKind, pk->scope);
    NSColor *ic = hg_mix(0xFFFFFF, 0.62, HG_GREEN, 0.96, on);
    ac_icon(ctx, g, AC_SPINE + 6.0, mid, 12.0, NSFontWeightMedium, ic);
    CGFloat tx = AC_SPINE + 19.0, room = CGRectGetMinX(track) - 12.0 - tx;
    NSString *label = [NSString stringWithFormat:@"Always send from %@", pk->scope];
    int font = HG_F_LEAD;
    HexAnnotSessionRow *sel = (pk->alwaysChecked || pk->shiftHeld) ? [pk selectedRow] : nil;
    if (sel && sel->title.length > 0) {
        NSString *hint = [NSString stringWithFormat:@"Always send %@ \u2192 %@", pk->scope, sel->title];
        NSString *prefix = [NSString stringWithFormat:@"Always send %@ \u2192 ", pk->scope];
        if (hg_text_w(hint, HG_F_LEAD) <= room) { label = hint; }
        else if (hg_text_w(hint, HG_F_SMALL) <= room || hg_text_w(prefix, HG_F_SMALL) + 40.0 <= room) { label = hint; font = HG_F_SMALL; }
    }
    hg_text(ctx, label, font, tx, mid, room, -1, hg_white(0.74 + 0.22 * on));
}
// `h` is how tall the list is on screen. While that springs a row shows only once the glass has room for it, so
// none is ever cut by the bottom edge.
static inline void ac_draw_picker(CGContextRef ctx, HexAnnotPickerState *pk, CGFloat w, CGFloat h, NSInteger hover, NSInteger pressed, double nowSec) {
    CGFloat slip = h - pk->cachedH, foot = pk->alwaysR.size.height > 0.0 ? NSMinY(pk->alwaysR) - AC_FOOT_GAP + slip : h - AC_INSET;
    ac_draw_picker_search(ctx, pk, nowSec);
    for (NSInteger i = 0; i < pk->slotN; i++) {
        AcPickerSlot sl = pk->slots[i];
        CGFloat a = hg_unit(1.0 + (foot - NSMaxY(sl.rect)) / 16.0), span = w - 2.0 * AC_SPINE;
        if (a <= 0.004) continue;
        CGContextSetAlpha(ctx, a);
        if (sl.kind == 1) ac_draw_picker_row(ctx, pk, sl, hover, pressed);
        else if (sl.kind == 0) hg_text(ctx, sl.isSuggestedHeader ? @"Suggested" : @"Recent", HG_F_HEAD, AC_SPINE, NSMinY(sl.rect) + 14.5, span, -1, hg_white(0.62));
        else hg_text(ctx, @"No sessions match", HG_F_LEAD, AC_SPINE, NSMidY(sl.rect), span, -1, hg_white(0.58));
    }
    CGContextSetAlpha(ctx, 1.0);
    NSInteger total = (NSInteger)pk->filtered.count;
    if (total > AC_MAX_VISIBLE_ROWS && pk->slotN > 0) {
        CGFloat top = NSMinY(pk->slots[0].rect) + 4.0;
        for (NSInteger i = 0; i < pk->slotN; i++) {
            if (pk->slots[i].kind == 1) { top = NSMinY(pk->slots[i].rect) + 2.0; break; }
        }
        CGFloat botInset = pk->alwaysR.size.height > 0.0 ? 2.0 : AC_CHIP_R - 2.0;
        CGFloat bot = MIN(foot, NSMaxY(pk->slots[pk->slotN - 1].rect)) - botInset;
        CGFloat trackH = bot - top;
        if (trackH > 24.0) {
            CGFloat thumbH = MIN(trackH, MAX(20.0, trackH * ((CGFloat)AC_MAX_VISIBLE_ROWS / (CGFloat)total)));
            CGFloat frac = hg_unit((double)pk->scrollTop / (double)(total - AC_MAX_VISIBLE_ROWS));
            hg_fill(ctx, CGRectMake(ac_snap(w - 4.5), top + (trackH - thumbH) * frac, 2.5, thumbH), 1.25, hg_white(0.24));
        }
    }
    if (pk->alwaysR.size.height <= 0.0) return;
    hg_fill(ctx, CGRectMake(AC_SPINE, ac_snap(foot + AC_FOOT_GAP * 0.5), w - 2.0 * AC_SPINE, 0.5), 0.0, hg_white(HG_HAIR));
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, 0.0, slip);
    ac_draw_picker_always(ctx, pk, hover, pressed);
    CGContextRestoreGState(ctx);
}

#endif
