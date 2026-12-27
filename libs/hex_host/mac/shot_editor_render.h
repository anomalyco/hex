// Screenshot Editor v11 (#4176, #4267, #4278): model, palette, 10-tool geometry,
// additive z-order renderer, 7 text styles, 4 pure-C/CG redact modes, and PNG/JPEG export.
#ifndef HEX_SHOT_EDITOR_RENDER_H
#define HEX_SHOT_EDITOR_RENDER_H

#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import "hex_glass_kit.h"
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <errno.h>
#include <fcntl.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#define SE_MAX_FILE_BYTES (64ULL * 1024ULL * 1024ULL)
#define SE_PATH_MAX 4096

typedef NS_ENUM(NSInteger, SeTool) {
    SE_TOOL_SELECT = 0, SE_TOOL_PEN, SE_TOOL_LINE, SE_TOOL_ARROW, SE_TOOL_SHAPE,
    SE_TOOL_HIGHLIGHT, SE_TOOL_SPOTLIGHT, SE_TOOL_REDACT, SE_TOOL_TEXT, SE_TOOL_CROP,
};
#define SE_TOOL_COUNT 10
typedef NS_ENUM(NSInteger, SeShape) { SE_SHAPE_RECT = 0, SE_SHAPE_ROUNDED, SE_SHAPE_ELLIPSE };
typedef NS_ENUM(NSInteger, SeTextStyle) {
    SE_TS_STANDARD = 0, SE_TS_ROUNDED, SE_TS_OUTLINED, SE_TS_MONO,
    SE_TS_LABEL, SE_TS_MONO_LABEL, SE_TS_PILL,
};
typedef NS_ENUM(NSInteger, SeRedactMode) {
    SE_REDACT_PIXELATE = 0, SE_REDACT_SECURE, SE_REDACT_SMOOTH, SE_REDACT_BLACK,
};
typedef NS_ENUM(NSInteger, SePickerKind) {
    SE_PK_COLOR = 0, SE_PK_WIDTH, SE_PK_SHAPE, SE_PK_SPOTLIGHT,
    SE_PK_MASK, SE_PK_OPACITY, SE_PK_BACKGROUND, SE_PK_FONT, SE_PK_TEXT, SE_PK_COUNT,
};
typedef NS_ENUM(NSInteger, SePopupKind) {
    SE_POPUP_NONE = 0, SE_POPUP_PICKER, SE_POPUP_COMMENT,
    SE_POPUP_MORE, SE_POPUP_MARKS, SE_POPUP_SEND,
};
typedef NS_ENUM(NSInteger, SeIconId) {
    SE_IC_SELECT = 0, SE_IC_PEN, SE_IC_LINE, SE_IC_ARROW, SE_IC_BOX,
    SE_IC_HIGHLIGHT, SE_IC_SPOTLIGHT, SE_IC_REDACT, SE_IC_TEXT, SE_IC_CROP,
    SE_IC_UNDO, SE_IC_REDO, SE_IC_SEND, SE_IC_COPY, SE_IC_MORE,
    SE_IC_CHEVRON_DOWN, SE_IC_CHECK, SE_IC_TRASH, SE_IC_COMMENT, SE_IC_ARROW_UP,
    SE_IC_SH_RECT, SE_IC_SH_RECT_F, SE_IC_SH_ROUND, SE_IC_SH_ROUND_F,
    SE_IC_SH_OVAL, SE_IC_SH_OVAL_F, SE_IC_MK_PIXELATE, SE_IC_MK_SECURE, SE_IC_MK_SMOOTH, SE_IC_MK_BLACK,
    SE_IC_SAVE, SE_IC_CHEVRON_RIGHT, SE_IC_RESET, SE_IC_LIST, SE_IC_PIN, SE_IC_FOLDER, SE_IC_CLOSE, SE_IC_SEARCH,
};
enum { SE_PLATE_TOOLS = 0, SE_PLATE_OPTIONS, SE_PLATE_HISTORY, SE_PLATE_ACTIONS, SE_PLATE_COUNT };
enum {
    SE_HIT_NONE = 0, SE_HIT_TOOL_BASE = 100, SE_HIT_PICKER_BASE = 200,
    SE_HIT_TOGGLE_FILL = 220, SE_HIT_TOGGLE_COMMENT = 221, SE_HIT_SLIDER = 222,
    SE_HIT_CROP_RESET = 223, SE_HIT_CROP_DONE = 224,
    SE_HIT_UNDO = 230, SE_HIT_REDO = 231, SE_HIT_SEND = 232, SE_HIT_COPY = 233, SE_HIT_MORE = 234,
    SE_HIT_PIN_BASE = 300, SE_HIT_POPUP_SHELL = 400, SE_HIT_CHOICE_BASE = 500,
    SE_HIT_COMMENT_DELETE = 600, SE_HIT_COMMENT_SAVE = 601,
    SE_HIT_MORE_UNDO = 700, SE_HIT_MORE_REDO = 701, SE_HIT_MORE_MARKS = 702,
    SE_HIT_MORE_DELETE = 703, SE_HIT_MORE_CLEAR = 704, SE_HIT_MORE_SAVE = 705,
    SE_HIT_MORE_PIN = 706, SE_HIT_MORE_REVEAL = 707, SE_HIT_MORE_CLOSE = 708,
    SE_HIT_MARK_PICK_BASE = 1000, SE_HIT_MARK_DEL_BASE = 2500,
    SE_HIT_SEND_ROW_BASE = 4000, SE_HIT_SEND_INPUT = 4500,
};
enum { SE_SEND_ACT_COPY = 1, SE_SEND_ACT_SAVE_AS, SE_SEND_ACT_PIN, SE_SEND_ACT_REVEAL, SE_SEND_ACT_SESSION };

// Pieces of glass 38 high with round 28 pt buttons, an even 5 pt in from every edge.
static const CGFloat SE_PAD = 10.0, SE_GAP = 10.0, SE_MIN_W = 560.0, SE_MARKUP_W = 1088.0;
static const CGFloat SE_TOOLS_H = 38.0, SE_PLATE_IN = 5.0, SE_PLATE_GAP = 8.0, SE_ROW_COMPACT = 28.0, SE_ITEM_H = 28.0;
static const CGFloat SE_MARGIN = 48.0, SE_CROP_PAD = 12.0, SE_PANEL_RADIUS = 29.0, SE_INNER_RADIUS = 8.0;
static const CGFloat SE_OPT_GAP = 2.0, SE_LIST_W = 320.0, SE_LIST_ROW_H = 32.0, SE_MORE_W = 224.0;
static const CGFloat SE_SLIDER_W = 108.0, SE_SLIDER_KNOB = 14.0, SE_HANDLE_SIZE = 9.0;
static const CGFloat SE_TOOLS_W = SE_TOOL_COUNT * 28.0 + 10.0;
static const NSInteger SE_MAX_MARKS = 1024, SE_MAX_POINTS = 1500, SE_MAX_UNDO = 64;

static const uint32_t SE_PALETTE[10] = {
    0x171717, 0xed3838, 0xff812d, 0xffdc00, 0x26b653,
    0x00b9aa, 0x2477ed, 0x9551ed, 0xff54a7, 0xffffff,
};
static const uint32_t SE_HIGHLIGHTERS[10] = {
    0xffdc00, 0xff912f, 0xff7161, 0xff72b9, 0xc491ff,
    0x58baff, 0x4cdeef, 0x50e887, 0xffffff, 0x171717,
};
static const uint16_t SE_WIDTHS[9] = { 1, 2, 3, 4, 6, 8, 12, 16, 24 };
static const uint16_t SE_FONT_SIZES[16] = { 10, 12, 13, 14, 16, 18, 20, 24, 30, 32, 36, 48, 60, 72, 96, 144 };
static const uint8_t SE_OPACITIES[5] = { 20, 40, 60, 80, 100 };

typedef struct { uint32_t hex; CGFloat a; } SeRgba;
typedef struct { BOOL dark; SeRgba window, plate, edge; } SePal; // plate stands in for the toolbar's glass in a picture
static inline SePal se_palette(BOOL dark) {
    if (dark) return (SePal){ YES, {0x1c1c1e,1}, {0xffffff,0.09}, {0xffffff,0.14} };
    return (SePal){ NO, {0xf3f3f6,1}, {0xffffff,0.9}, {0x000000,0.10} };
}
static inline SeRgba se_rgba(uint32_t hex, CGFloat a) { return (SeRgba){ hex, a }; }
static inline NSColor *se_nscolor(SeRgba c) {
    return [NSColor colorWithSRGBRed:((c.hex >> 16) & 255) / 255.0 green:((c.hex >> 8) & 255) / 255.0 blue:(c.hex & 255) / 255.0 alpha:c.a];
}
static inline void se_set_fill(CGContextRef ctx, SeRgba c) { CGContextSetFillColorWithColor(ctx, se_nscolor(c).CGColor); }
static inline void se_set_stroke(CGContextRef ctx, SeRgba c) { CGContextSetStrokeColorWithColor(ctx, se_nscolor(c).CGColor); }
static inline void se_add_rrect(CGContextRef ctx, CGRect r, CGFloat rad) {
    if (r.size.width <= 0.0 || r.size.height <= 0.0) return;
    CGFloat rr = fmin(fmax(rad, 0.0), 0.5 * fmin(r.size.width, r.size.height));
    if (rr <= 0.01) { CGContextAddRect(ctx, r); return; }
    CGPathRef p = CGPathCreateWithRoundedRect(r, rr, rr, NULL);
    CGContextAddPath(ctx, p); CGPathRelease(p);
}
static inline void se_fill_rrect(CGContextRef ctx, CGRect r, CGFloat rad, SeRgba c) {
    CGContextBeginPath(ctx); se_add_rrect(ctx, r, rad); se_set_fill(ctx, c); CGContextFillPath(ctx);
}
static inline uint32_t se_contrast_ink(uint32_t hex) {
    return (30u * ((hex >> 16) & 255) + 59u * ((hex >> 8) & 255) + 11u * (hex & 255) > 15000u) ? 0x171717u : 0xffffffu;
}
static inline uint32_t se_mix_hex(uint32_t a, uint32_t b, CGFloat t) {
    CGFloat u = fmin(fmax(t, 0.0), 1.0), v = 1.0 - u;
    uint32_t r = (uint32_t)llround(((a >> 16) & 255) * v + ((b >> 16) & 255) * u);
    uint32_t g = (uint32_t)llround(((a >> 8) & 255) * v + ((b >> 8) & 255) * u);
    uint32_t bl = (uint32_t)llround((a & 255) * v + (b & 255) * u);
    return (r << 16) | (g << 8) | bl;
}
static inline CGFloat se_measure_text(NSString *s, NSFont *f) {
    return (s.length && f) ? ceil([s sizeWithAttributes:@{ NSFontAttributeName: f }].width) : 0.0;
}
static inline NSFont *se_mark_font(SeTextStyle ts, CGFloat pxSize) {
    CGFloat sz = fmax(pxSize, 4.0);
    if (ts == SE_TS_MONO || ts == SE_TS_MONO_LABEL) return [NSFont monospacedSystemFontOfSize:sz weight:NSFontWeightSemibold];
    if (ts == SE_TS_ROUNDED) {
        NSFont *base = [NSFont systemFontOfSize:sz weight:NSFontWeightSemibold];
        NSFontDescriptor *d = [base.fontDescriptor fontDescriptorWithDesign:NSFontDescriptorSystemDesignRounded];
        return (d ? [NSFont fontWithDescriptor:d size:sz] : nil) ?: base;
    }
    return [NSFont systemFontOfSize:sz weight:NSFontWeightBold];
}

// ---- Hit list ----
#define SE_MAX_HITS 256
typedef struct { CGRect rect; int tag; BOOL enabled, pointer; } SeHit;
typedef struct { SeHit items[SE_MAX_HITS]; int count; } SeHitList;
static inline void se_hit_add(SeHitList *h, CGRect r, int tag, BOOL en, BOOL ptr) {
    if (h && h->count < SE_MAX_HITS) h->items[h->count++] = (SeHit){ r, tag, en, ptr };
}
static inline int se_hit_test(const SeHitList *h, CGPoint p, BOOL *outPtr) {
    if (outPtr) *outPtr = NO;
    for (int i = h ? h->count - 1 : -1; i >= 0; i--) {
        if (CGRectContainsPoint(h->items[i].rect, p)) {
            if (outPtr) *outPtr = h->items[i].enabled && h->items[i].pointer;
            return h->items[i].enabled ? h->items[i].tag : SE_HIT_NONE;
        }
    }
    return SE_HIT_NONE;
}
static inline BOOL se_hit_in_popup(const SeHitList *h, CGPoint p) {
    for (int i = h ? h->count - 1 : -1; i >= 0; i--)
        if (h->items[i].tag == SE_HIT_POPUP_SHELL && CGRectContainsPoint(h->items[i].rect, p)) return YES;
    return NO;
}

// ---- Model structs & ObjC value objects ----
typedef struct {
    uint32_t color; uint16_t size; SeShape shape; SeTextStyle text;
    uint8_t opacity, bgOpacity, strength; SeRedactMode redaction; BOOL filled;
} SeStyle;
static inline SeStyle se_style_default(void) { return (SeStyle){ SE_PALETTE[1], 4, SE_SHAPE_RECT, SE_TS_STANDARD, 40, 100, 40, SE_REDACT_BLACK, NO }; }
static inline SeStyle se_style_highlight(void) { SeStyle s = se_style_default(); s.color = SE_HIGHLIGHTERS[0]; return s; }
static inline SeStyle se_style_text(void) { SeStyle s = se_style_default(); s.size = 24; return s; }
static inline BOOL se_text_is_backed(SeTextStyle t) { return t == SE_TS_LABEL || t == SE_TS_MONO_LABEL || t == SE_TS_PILL; }
static inline NSString *se_tool_name(SeTool t) {
    static NSString *const k[] = {@"Select",@"Pen",@"Line",@"Arrow",@"Shape",@"Highlight",@"Spotlight",@"Redact",@"Text",@"Crop"};
    return (t >= 0 && t < SE_TOOL_COUNT) ? k[t] : @"";
}
static inline NSString *se_shape_name(SeShape s) { return s == SE_SHAPE_ROUNDED ? @"Rounded" : (s == SE_SHAPE_ELLIPSE ? @"Ellipse" : @"Rectangle"); }
static inline NSString *se_redact_name(SeRedactMode m) {
    static NSString *const k[] = {@"Pixelate",@"Blur (secure)",@"Blur (smooth)",@"Black Out"};
    return (m >= 0 && m <= SE_REDACT_BLACK) ? k[m] : @"Black Out";
}
static inline NSString *se_text_style_name(SeTextStyle t) {
    static NSString *const k[] = {@"Standard",@"Rounded",@"Outlined",@"Mono",@"Label",@"Mono label",@"Pill"};
    return (t >= 0 && t <= SE_TS_PILL) ? k[t] : @"Standard";
}
static inline NSString *se_opacity_name(uint8_t v) {
    switch (v) { case 20: return @"Faint"; case 40: return @"Light"; case 60: return @"Medium"; case 80: return @"Strong"; case 100: return @"Full"; default: return [NSString stringWithFormat:@"%u%%", v]; }
}

@interface SeMark : NSObject <NSCopying>
@property (nonatomic) SeTool tool;
@property (nonatomic, strong) NSMutableArray<NSValue *> *points;
@property (nonatomic) SeStyle style;
@property (nonatomic, copy) NSString *text, *comment;
+ (instancetype)markWithTool:(SeTool)tool at:(CGPoint)pt style:(SeStyle)style;
+ (instancetype)markWithTool:(SeTool)tool from:(CGPoint)a to:(CGPoint)b style:(SeStyle)style;
- (CGRect)boundsWithScale:(CGFloat)scale;
@end
@implementation SeMark
+ (instancetype)markWithTool:(SeTool)tool at:(CGPoint)pt style:(SeStyle)style {
    SeMark *m = [[SeMark alloc] init]; m.tool = tool; m.style = style; m.text = @""; m.comment = @"";
    m.points = [NSMutableArray arrayWithObject:[NSValue valueWithPoint:pt]];
    if (tool != SE_TOOL_PEN && tool != SE_TOOL_TEXT) [m.points addObject:[NSValue valueWithPoint:pt]];
    return m;
}
+ (instancetype)markWithTool:(SeTool)tool from:(CGPoint)a to:(CGPoint)b style:(SeStyle)style {
    SeMark *m = [self markWithTool:tool at:a style:style];
    if (m.points.count >= 2) m.points[1] = [NSValue valueWithPoint:b]; else [m.points addObject:[NSValue valueWithPoint:b]];
    return m;
}
- (id)copyWithZone:(NSZone *)zone {
    SeMark *c = [[SeMark allocWithZone:zone] init];
    c.tool = _tool; c.style = _style; c.text = [_text copy]; c.comment = [_comment copy]; c.points = [_points mutableCopy];
    return c;
}
- (CGRect)boundsWithScale:(CGFloat)scale {
    if (_points.count == 0) return CGRectZero;
    if (_tool == SE_TOOL_TEXT) {
        CGPoint p = _points[0].pointValue; CGFloat fsz = (CGFloat)_style.size * scale;
        NSFont *f = se_mark_font(_style.text, fsz);
        CGFloat tw = _text.length ? [_text sizeWithAttributes:@{ NSFontAttributeName: f }].width : fsz * 0.6, th = fsz * 1.25;
        if (se_text_is_backed(_style.text) && _text.length) {
            CGFloat px = fsz * (_style.text == SE_TS_PILL ? 0.56 : 0.32), py = fsz * 0.15;
            return CGRectMake(p.x - px, p.y - py, tw + 2.0 * px, th + 2.0 * py);
        }
        return CGRectMake(p.x, p.y, tw, th);
    }
    CGPoint p0 = _points[0].pointValue; CGFloat x0 = p0.x, y0 = p0.y, x1 = p0.x, y1 = p0.y;
    for (NSValue *v in _points) { CGPoint p = v.pointValue; x0 = fmin(x0, p.x); y0 = fmin(y0, p.y); x1 = fmax(x1, p.x); y1 = fmax(y1, p.y); }
    return CGRectMake(x0, y0, x1 - x0, y1 - y0);
}
@end

@interface SeUndoEntry : NSObject
@property (nonatomic, strong) NSArray<SeMark *> *marks;
@property (nonatomic) BOOL hasCrop; @property (nonatomic) CGRect crop;
@property (nonatomic) uint8_t dim; @property (nonatomic) NSInteger selectedIdx;
@end
@implementation SeUndoEntry @end

@interface SeSendRow : NSObject
@property (nonatomic, copy) NSString *title, *folder; @property (nonatomic) NSInteger actionId;
+ (instancetype)row:(NSString *)title folder:(NSString *)folder action:(NSInteger)act;
@end
@implementation SeSendRow
+ (instancetype)row:(NSString *)title folder:(NSString *)folder action:(NSInteger)act {
    SeSendRow *r = [[SeSendRow alloc] init]; r.title = title; r.folder = folder ?: @""; r.actionId = act; return r;
}
@end

typedef struct {
    CGRect panel, image, copy, viewport, plate[SE_PLATE_COUNT];
    CGFloat cropPad, fit, scale;
    CGSize shotPx;
    BOOL showHistory, compactCopy;
} SeLayout;

typedef struct {
    BOOL snapshotMode, dark, canUndo, canRedo, hasCrop, arrowComment, copiedFlash, savedFlash, hasWindow, isTyping;
    SeTool tool; SeStyle toolStyles[SE_TOOL_COUNT]; SeStyle typingStyle;
    CGRect crop; uint8_t dim;
    CGFloat zoom, shotScale, popupScrollY;
    NSInteger selectedIdx, hoverTag, commentMarkIdx, editingTextIdx, sendSelected;
    SePopupKind popup; SePickerKind openPicker;
    CGPoint typingAt;
} SeState;

static inline SeStyle se_active_style(const SeState *st, NSArray<SeMark *> *marks) {
    if (st->isTyping) return st->typingStyle;
    if (st->selectedIdx >= 0 && (NSUInteger)st->selectedIdx < marks.count) return marks[(NSUInteger)st->selectedIdx].style;
    return st->toolStyles[st->tool];
}
static inline SeTool se_active_tool(const SeState *st, NSArray<SeMark *> *marks) {
    if (st->isTyping) return SE_TOOL_TEXT;
    if (st->tool == SE_TOOL_SELECT && st->selectedIdx >= 0 && (NSUInteger)st->selectedIdx < marks.count) return marks[(NSUInteger)st->selectedIdx].tool;
    return st->tool;
}

// ---- Exact pure-C separable box blur & redactions (`effects.rs` / `effects/blur.rs`) ----
static inline int se_box_radius(double sigma) { int r = (int)llround(sqrt(sigma * sigma + 0.25) - 0.5); return r < 1 ? 1 : r; }
static inline void se_blur_1d(const uint8_t *src, uint8_t *dst, int len, int stride, int ch, int rad, BOOL cLo, BOOL cHi, uint8_t padVal) {
    int cnt = rad * 2 + 1, half = cnt / 2;
    uint32_t s[3] = {0, 0, 0};
    for (int k = -rad; k <= rad; k++) {
        for (int c = 0; c < ch; c++) {
            uint8_t v = (k < 0) ? (cLo ? src[c] : padVal) : (k >= len ? (cHi ? src[(len - 1) * stride + c] : padVal) : src[k * stride + c]);
            s[c] += v;
        }
    }
    for (int i = 0; i < len; i++) {
        int lv = i - rad, en = i + rad + 1;
        for (int c = 0; c < ch; c++) {
            dst[i * stride + c] = (uint8_t)((s[c] + (uint32_t)half) / (uint32_t)cnt);
            uint8_t vl = (lv < 0) ? (cLo ? src[c] : padVal) : (lv >= len ? (cHi ? src[(len - 1) * stride + c] : padVal) : src[lv * stride + c]);
            uint8_t ve = (en < 0) ? (cLo ? src[c] : padVal) : (en >= len ? (cHi ? src[(len - 1) * stride + c] : padVal) : src[en * stride + c]);
            s[c] = s[c] + ve - vl;
        }
    }
}
static inline void se_box_blur_3pass(uint8_t *buf, int w, int h, int ch, int rad, BOOL cL, BOOL cR, BOOL cT, BOOL cB, uint8_t padVal) {
    uint8_t *tmp = (uint8_t *)malloc((size_t)w * (size_t)h * (size_t)ch);
    if (!tmp) return;
    int rs = w * ch;
    for (int p = 0; p < 3; p++) {
        for (int y = 0; y < h; y++) se_blur_1d(buf + y * rs, tmp + y * rs, w, ch, ch, rad, cL, cR, padVal);
        for (int x = 0; x < w; x++) se_blur_1d(tmp + x * ch, buf + x * ch, h, rs, ch, rad, cT, cB, padVal);
    }
    free(tmp);
}
static inline CGImageRef se_create_rgba_image(const uint8_t *rgba, int w, int h) CF_RETURNS_RETAINED {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef bctx = CGBitmapContextCreate(NULL, (size_t)w, (size_t)h, 8, (size_t)w * 4, cs,
                                              kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(cs);
    if (!bctx) return NULL;
    memcpy(CGBitmapContextGetData(bctx), rgba, (size_t)w * (size_t)h * 4);
    CGImageRef img = CGBitmapContextCreateImage(bctx); CGContextRelease(bctx); return img;
}
static inline CGImageRef se_make_redact_patch(CGImageRef base, CGSize shotPx, CGRect bounds, SeStyle st, CGFloat scale) CF_RETURNS_RETAINED {
    int imgW = (int)shotPx.width, imgH = (int)shotPx.height;
    int fl = (int)llround(bounds.origin.x), ft = (int)llround(bounds.origin.y);
    int fr = (int)llround(CGRectGetMaxX(bounds)), fb = (int)llround(CGRectGetMaxY(bounds));
    int x0 = fl < 0 ? 0 : fl, y0 = ft < 0 ? 0 : ft, x1 = fr > imgW ? imgW : fr, y1 = fb > imgH ? imgH : fb;
    int w = x1 - x0, h = y1 - y0;
    if (w <= 0 || h <= 0) return NULL;
    size_t area = (size_t)w * (size_t)h;
    uint8_t *out = (uint8_t *)calloc(area, 4);
    if (!out) return NULL;
    double strength = (double)(st.strength > 100 ? 100 : st.strength), sc = scale > 0.0 ? (double)scale : 1.0;

    if (st.redaction == SE_REDACT_SECURE) {
        int rad = se_box_radius((3.0 + strength * 0.23) * sc), pad = rad * 3;
        int ml = x0 - pad < fl ? fl : x0 - pad, mt = y0 - pad < ft ? ft : y0 - pad;
        int mr = x1 + pad > fr ? fr : x1 + pad, mb = y1 + pad > fb ? fb : y1 + pad;
        int mw = mr - ml, mh = mb - mt;
        uint8_t *mask = (uint8_t *)calloc((size_t)mw * (size_t)mh, 1);
        if (!mask) { free(out); return NULL; }
        double fullH = (double)(fb - ft), step = 12.0 * sc;
        long long k = ml > fl ? (long long)((ml - fl) / step) - 1 : 0; if (k < 0) k = 0;
        for (;; k++) {
            long long idx = k * 12; double bl = fl + idx * sc; if (bl >= mr) break;
            double bw = (double)(5 + (idx % 7)) * sc;
            if (bl + bw <= ml) continue;
            double bt = ft + fullH * 0.25, bh = fullH * (0.35 + 0.2 * sin((double)idx));
            int xs = (int)fmax(floor(bl), ml), xe = (int)fmin(ceil(bl + bw), mr);
            int ys = (int)fmax(floor(bt), mt), ye = (int)fmin(ceil(bt + bh), mb);
            for (int y = ys; y < ye; y++) if (y + 0.5 >= bt && y + 0.5 < bt + bh)
                for (int x = xs; x < xe; x++) if (x + 0.5 >= bl && x + 0.5 < bl + bw) mask[(y - mt) * mw + (x - ml)] = 255;
        }
        se_box_blur_3pass(mask, mw, mh, 1, rad, NO, NO, NO, NO, 0);
        const uint32_t bg[3] = {0xc7, 0xcb, 0xd1}, ink[3] = {0x67, 0x72, 0x7f};
        for (int ly = 0; ly < h; ly++) for (int lx = 0; lx < w; lx++) {
            uint32_t a = mask[(y0 - mt + ly) * mw + (x0 - ml + lx)];
            uint8_t *o = out + ((size_t)ly * (size_t)w + (size_t)lx) * 4;
            for (int c = 0; c < 3; c++) o[c] = (uint8_t)((bg[c] * (255u - a) + ink[c] * a + 127u) / 255u);
            o[3] = 255;
        }
        free(mask);
    } else if (base) {
        uint8_t *src = (uint8_t *)calloc(area, 4);
        CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef sctx = src ? CGBitmapContextCreate(src, (size_t)w, (size_t)h, 8, (size_t)w * 4, cs,
                                                        kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big) : NULL;
        CGColorSpaceRelease(cs);
        if (sctx) {
            CGContextSetRGBFillColor(sctx, 1, 1, 1, 1); CGContextFillRect(sctx, CGRectMake(0, 0, w, h));
            CGImageRef sub = CGImageCreateWithImageInRect(base, CGRectMake(x0, y0, w, h));
            if (sub) { CGContextDrawImage(sctx, CGRectMake(0, 0, w, h), sub); CGImageRelease(sub); }
            CGContextRelease(sctx);
        }
        if (st.redaction == SE_REDACT_PIXELATE) {
            double block = (2.0 + strength * 0.24) * sc, fw = fmax((double)(fr - fl), 1.0), fh = fmax((double)(fb - ft), 1.0);
            int cols = (int)fmax(ceil(fw / block), 1.0), rows = (int)fmax(ceil(fh / block), 1.0);
            size_t cn = (size_t)cols * (size_t)rows;
            uint64_t *sum = (uint64_t *)calloc(cn * 3, sizeof(uint64_t));
            uint32_t *cnt = (uint32_t *)calloc(cn, sizeof(uint32_t));
            if (sum && cnt && src) {
                for (int pass = 0; pass < 2; pass++) for (int ly = 0; ly < h; ly++) {
                    int cr = (int)fmin(fmax(floor(((y0 + ly + 0.5 - ft) / fh) * rows), 0.0), rows - 1.0);
                    for (int lx = 0; lx < w; lx++) {
                        int cc = (int)fmin(fmax(floor(((x0 + lx + 0.5 - fl) / fw) * cols), 0.0), cols - 1.0);
                        size_t sl = (size_t)cr * (size_t)cols + (size_t)cc, off = ((size_t)ly * (size_t)w + (size_t)lx) * 4;
                        if (pass == 0) { sum[sl*3]+=src[off]; sum[sl*3+1]+=src[off+1]; sum[sl*3+2]+=src[off+2]; cnt[sl]++; }
                        else { uint32_t c = cnt[sl]; for (int k2 = 0; k2 < 3; k2++) out[off+k2] = c ? (uint8_t)((sum[sl*3+k2]+c/2)/c) : 255; out[off+3] = 255; }
                    }
                }
            }
            free(sum); free(cnt);
        } else {
            int rad = se_box_radius((1.0 + strength * 0.24) * sc);
            uint8_t *buf = (uint8_t *)malloc(area * 3);
            if (buf && src) {
                for (size_t i = 0; i < area; i++) { buf[i*3]=src[i*4]; buf[i*3+1]=src[i*4+1]; buf[i*3+2]=src[i*4+2]; }
                se_box_blur_3pass(buf, w, h, 3, rad, fl < 0, fr > imgW, ft < 0, fb > imgH, 255);
                for (size_t i = 0; i < area; i++) { out[i*4]=buf[i*3]; out[i*4+1]=buf[i*3+1]; out[i*4+2]=buf[i*3+2]; out[i*4+3]=255; }
            }
            free(buf);
        }
        free(src);
    }
    CGImageRef res = se_create_rgba_image(out, w, h); free(out); return res;
}

// ---- Text style & mark drawing (flipped shot space) ----
static inline void se_draw_text_label(CGContextRef ctx, CGPoint origin, NSString *text, SeStyle st, CGFloat factor) {
    if (!text.length) return;
    CGFloat fsz = (CGFloat)st.size * factor, lh = fsz * 1.25;
    NSFont *font = se_mark_font(st.text, fsz);
    NSSize sz = [text sizeWithAttributes:@{ NSFontAttributeName: font }];
    uint32_t fgHex = st.color, cHex = se_contrast_ink(st.color);
    if (se_text_is_backed(st.text)) {
        BOOL pill = (st.text == SE_TS_PILL);
        CGFloat px = fsz * (pill ? 0.56 : 0.32), py = fsz * 0.15;
        CGFloat rad = pill ? (lh + 2.0 * py) * 0.5 : (st.text == SE_TS_MONO_LABEL ? 2.0 * factor : fsz * 0.22);
        se_fill_rrect(ctx, CGRectMake(origin.x - px, origin.y - py, sz.width + 2.0 * px, lh + 2.0 * py),
                      rad, se_rgba(st.color, (CGFloat)(st.bgOpacity > 100 ? 100 : st.bgOpacity) / 100.0));
        fgHex = cHex;
    }
    CGPoint dp = CGPointMake(origin.x, origin.y + (lh - sz.height) * 0.5);
    NSGraphicsContext *prev = [NSGraphicsContext currentContext];
    [NSGraphicsContext setCurrentContext:[NSGraphicsContext graphicsContextWithCGContext:ctx flipped:YES]];
    if (st.text == SE_TS_OUTLINED) {
        CGContextSaveGState(ctx);
        CGContextSetLineJoin(ctx, kCGLineJoinRound);
        [text drawAtPoint:dp withAttributes:@{ NSFontAttributeName: font, NSStrokeColorAttributeName: se_nscolor(se_rgba(cHex, 1)), NSStrokeWidthAttributeName: @(18.0) }];
        CGContextRestoreGState(ctx);
    }
    [text drawAtPoint:dp withAttributes:@{ NSFontAttributeName: font, NSForegroundColorAttributeName: se_nscolor(se_rgba(fgHex, 1)) }];
    [NSGraphicsContext setCurrentContext:prev];
}

static inline void se_add_shape_path(CGContextRef ctx, SeShape sh, CGRect r, CGFloat scaleFit) {
    if (sh == SE_SHAPE_ELLIPSE) CGContextAddEllipseInRect(ctx, r);
    else if (sh == SE_SHAPE_ROUNDED) se_add_rrect(ctx, r, fmin(fmin(22.0 * scaleFit, r.size.width * 0.25), r.size.height * 0.25));
    else CGContextAddRect(ctx, r);
}

static inline void se_draw_mark(CGContextRef ctx, SeMark *m, CGImageRef base, CGSize shotPx, CGFloat fit, CGFloat scale, uint8_t dim) {
    if (!m || m.points.count == 0) return;
    SeStyle st = m.style; CGFloat sf = scale * fit, lw = (st.size > 0 ? (CGFloat)st.size : 4.0) * sf;
    SeRgba col = se_rgba(st.color, 1.0);
    if (m.tool == SE_TOOL_TEXT) { CGPoint p = m.points[0].pointValue; se_draw_text_label(ctx, CGPointMake(p.x * fit, p.y * fit), m.text, st, sf); return; }
    if (m.tool == SE_TOOL_PEN) {
        CGContextSaveGState(ctx); CGContextSetLineCap(ctx, kCGLineCapRound); CGContextSetLineJoin(ctx, kCGLineJoinRound);
        CGContextSetLineWidth(ctx, lw); se_set_stroke(ctx, col);
        CGPoint p0 = m.points[0].pointValue; CGContextMoveToPoint(ctx, p0.x * fit, p0.y * fit);
        if (m.points.count == 1) CGContextAddLineToPoint(ctx, p0.x * fit + 0.01, p0.y * fit);
        for (NSUInteger i = 1; i < m.points.count; i++) { CGPoint p = m.points[i].pointValue; CGContextAddLineToPoint(ctx, p.x * fit, p.y * fit); }
        CGContextStrokePath(ctx); CGContextRestoreGState(ctx); return;
    }
    CGPoint a = m.points.firstObject.pointValue, b = m.points.lastObject.pointValue;
    CGPoint pa = CGPointMake(a.x * fit, a.y * fit), pb = CGPointMake(b.x * fit, b.y * fit);
    CGRect br = CGRectMake(fmin(a.x, b.x), fmin(a.y, b.y), fabs(b.x - a.x), fabs(b.y - a.y));
    CGRect vr = CGRectMake(br.origin.x * fit, br.origin.y * fit, br.size.width * fit, br.size.height * fit);

    if (m.tool == SE_TOOL_LINE || m.tool == SE_TOOL_ARROW) {
        CGContextSaveGState(ctx); CGContextSetLineCap(ctx, kCGLineCapRound); CGContextSetLineJoin(ctx, kCGLineJoinRound);
        CGContextSetLineWidth(ctx, lw); se_set_stroke(ctx, col);
        CGContextMoveToPoint(ctx, pa.x, pa.y); CGContextAddLineToPoint(ctx, pb.x, pb.y);
        if (m.tool == SE_TOOL_ARROW) {
            CGFloat dx = pb.x - pa.x, dy = pb.y - pa.y, len = hypot(dx, dy);
            if (len > 0.5) {
                CGFloat head = fmin(len * 0.6, (9.0 + (CGFloat)st.size * 2.5) * sf), ux = dx / len, uy = dy / len;
                for (int sgn = -1; sgn <= 1; sgn += 2) {
                    CGFloat ca = cos(sgn * 0.55), sa = sin(sgn * 0.55);
                    CGContextMoveToPoint(ctx, pb.x, pb.y);
                    CGContextAddLineToPoint(ctx, pb.x + (-ux * ca + uy * sa) * head, pb.y + (-ux * sa - uy * ca) * head);
                }
            }
        }
        CGContextStrokePath(ctx); CGContextRestoreGState(ctx);
    } else if (m.tool == SE_TOOL_SHAPE) {
        CGContextSaveGState(ctx); CGContextBeginPath(ctx); se_add_shape_path(ctx, st.shape, vr, sf);
        if (st.filled) { se_set_fill(ctx, col); CGContextFillPath(ctx); }
        else { CGContextSetLineWidth(ctx, lw); CGContextSetLineJoin(ctx, kCGLineJoinRound); se_set_stroke(ctx, col); CGContextStrokePath(ctx); }
        CGContextRestoreGState(ctx);
    } else if (m.tool == SE_TOOL_HIGHLIGHT) {
        CGFloat op = (CGFloat)(st.opacity > 100 ? 100 : st.opacity) / 100.0;
        if (op <= 0.0 || vr.size.width <= 0.1 || vr.size.height <= 0.1) return;
        CGContextSaveGState(ctx);
        if (st.color != 0xffffff && st.color != 0x171717) CGContextSetBlendMode(ctx, kCGBlendModeMultiply);
        CGContextBeginPath(ctx); se_add_shape_path(ctx, st.shape, vr, sf);
        se_set_fill(ctx, se_rgba(st.color, op)); CGContextFillPath(ctx); CGContextRestoreGState(ctx);
    } else if (m.tool == SE_TOOL_SPOTLIGHT) {
        CGFloat aDim = (CGFloat)(dim > 100 ? 100 : dim) / 100.0;
        if (aDim <= 0.0) return;
        CGContextSaveGState(ctx); CGContextBeginPath(ctx);
        CGContextAddRect(ctx, CGRectMake(0, 0, shotPx.width * fit, shotPx.height * fit));
        if (vr.size.width > 0.5 && vr.size.height > 0.5) se_add_shape_path(ctx, st.shape, vr, sf);
        se_set_fill(ctx, se_rgba(0x000000, aDim)); CGContextEOFillPath(ctx); CGContextRestoreGState(ctx);
    } else if (m.tool == SE_TOOL_REDACT && vr.size.width > 0.5 && vr.size.height > 0.5) {
        if (st.redaction == SE_REDACT_BLACK) { se_fill_rrect(ctx, vr, 0.0, se_rgba(0x000000, 1.0)); return; }
        CGImageRef patch = se_make_redact_patch(base, shotPx, br, st, scale);
        if (!patch) { se_fill_rrect(ctx, vr, 0.0, se_rgba(0x000000, 1.0)); return; }
        int x0 = (int)fmax(0, llround(br.origin.x)), y0 = (int)fmax(0, llround(br.origin.y));
        int x1 = (int)fmin(shotPx.width, llround(CGRectGetMaxX(br))), y1 = (int)fmin(shotPx.height, llround(CGRectGetMaxY(br)));
        CGRect dr = CGRectMake(x0 * fit, y0 * fit, (x1 - x0) * fit, (y1 - y0) * fit);
        CGContextSaveGState(ctx); CGContextTranslateCTM(ctx, dr.origin.x, dr.origin.y + dr.size.height); CGContextScaleCTM(ctx, 1.0, -1.0);
        CGContextSetInterpolationQuality(ctx, st.redaction == SE_REDACT_PIXELATE ? kCGInterpolationNone : kCGInterpolationMedium);
        CGContextDrawImage(ctx, CGRectMake(0, 0, dr.size.width, dr.size.height), patch);
        CGContextRestoreGState(ctx); CGImageRelease(patch);
    }
}

static inline void se_draw_selection(CGContextRef ctx, const SeState *st, NSArray<SeMark *> *marks, CGFloat fit, CGFloat scale) {
    if (st->isTyping || st->selectedIdx < 0 || (NSUInteger)st->selectedIdx >= marks.count) return;
    SeMark *m = marks[(NSUInteger)st->selectedIdx];
    CGRect br = [m boundsWithScale:scale], vr = CGRectMake(br.origin.x * fit, br.origin.y * fit, br.size.width * fit, br.size.height * fit);
    NSColor *line = hg_rgba(HG_BLUE, 1.0);
    if (m.tool == SE_TOOL_SHAPE || m.tool == SE_TOOL_REDACT || m.tool == SE_TOOL_SPOTLIGHT) {
        if (m.tool == SE_TOOL_REDACT) hg_stroke(ctx, CGRectInset(vr, -0.75, -0.75), 0.0, 1.5, line);
        else if (m.tool == SE_TOOL_SPOTLIGHT) { CGContextBeginPath(ctx); se_add_shape_path(ctx, m.style.shape, vr, scale * fit); CGContextSetLineWidth(ctx, 1.5); CGContextSetStrokeColorWithColor(ctx, line.CGColor); CGContextStrokePath(ctx); }
        CGFloat x1 = CGRectGetMaxX(vr), y1 = CGRectGetMaxY(vr);
        CGPoint cs[4] = {{vr.origin.x,vr.origin.y},{x1,vr.origin.y},{x1,y1},{vr.origin.x,y1}};
        for (int i = 0; i < 4; i++) hg_draw_handle(ctx, cs[i].x, cs[i].y, SE_HANDLE_SIZE);
    } else if ((m.tool == SE_TOOL_LINE || m.tool == SE_TOOL_ARROW) && st->tool == SE_TOOL_SELECT) {
        CGPoint a = m.points.firstObject.pointValue, b = m.points.lastObject.pointValue;
        hg_draw_handle(ctx, a.x * fit, a.y * fit, SE_HANDLE_SIZE);
        hg_draw_handle(ctx, b.x * fit, b.y * fit, SE_HANDLE_SIZE);
    } else if (st->tool == SE_TOOL_SELECT) hg_stroke(ctx, CGRectInset(vr, -6.0, -6.0), 5.0, 1.5, line);
}

// The part to be cut away darkens. What stays has a fine line, thirds to compose by, and a grip at each corner
// and side, all outside it so they hide nothing.
static inline void se_draw_crop_overlay(CGContextRef ctx, const SeState *st, SeLayout l) {
    if (st->tool != SE_TOOL_CROP) return;
    CGRect fr = st->hasCrop ? st->crop : CGRectMake(0, 0, l.shotPx.width, l.shotPx.height);
    CGRect ir = CGRectOffset(l.image, l.panel.origin.x, l.panel.origin.y);
    CGRect cr = CGRectMake(ir.origin.x + fr.origin.x * l.fit, ir.origin.y + fr.origin.y * l.fit, fr.size.width * l.fit, fr.size.height * l.fit);
    CGContextSaveGState(ctx); hg_clip(ctx, ir, SE_INNER_RADIUS);
    CGContextBeginPath(ctx); CGContextAddRect(ctx, ir); CGContextAddRect(ctx, cr);
    CGContextSetFillColorWithColor(ctx, hg_black(0.55).CGColor); CGContextEOFillPath(ctx); CGContextRestoreGState(ctx);
    CGFloat x0 = cr.origin.x, y0 = cr.origin.y, w = cr.size.width, h = cr.size.height, x1 = x0 + w, y1 = y0 + h;
    CGContextSetFillColorWithColor(ctx, hg_white(0.34).CGColor);
    for (int i = 1; i < 3; i++) {
        CGContextFillRect(ctx, CGRectMake(round(x0 + w * i / 3.0), y0, 0.5, h));
        CGContextFillRect(ctx, CGRectMake(x0, round(y0 + h * i / 3.0), w, 0.5));
    }
    CGContextSaveGState(ctx);
    CGContextSetShadowWithColor(ctx, CGSizeZero, 2.0, hg_black(0.55).CGColor);
    CGContextBeginTransparencyLayer(ctx, NULL);
    hg_stroke(ctx, CGRectInset(cr, -1.0, -1.0), 0.0, 1.0, hg_white(1.0));
    CGFloat t = 3.0, arm = fmin(20.0, fmin(w, h) * 0.3), bar = fmin(24.0, fmin(w, h) * 0.3);
    CGContextSetFillColorWithColor(ctx, hg_white(1.0).CGColor);
    for (int i = 0; i < 4; i++) {
        BOOL r = (i & 1) != 0, b = (i & 2) != 0;
        CGContextFillRect(ctx, CGRectMake(r ? x1 - arm : x0 - t, b ? y1 : y0 - t, arm + t, t));
        CGContextFillRect(ctx, CGRectMake(r ? x1 : x0 - t, b ? y1 - arm : y0 - t, t, arm + t));
    }
    CGContextFillRect(ctx, CGRectMake(x0 + (w - bar) * 0.5, y0 - t, bar, t));
    CGContextFillRect(ctx, CGRectMake(x0 + (w - bar) * 0.5, y1, bar, t));
    CGContextFillRect(ctx, CGRectMake(x0 - t, y0 + (h - bar) * 0.5, t, bar));
    CGContextFillRect(ctx, CGRectMake(x1, y0 + (h - bar) * 0.5, t, bar));
    CGContextEndTransparencyLayer(ctx);
    CGContextRestoreGState(ctx);
}

static inline void se_draw_comment_pins(CGContextRef ctx, const SeState *st, NSArray<SeMark *> *marks, SeLayout l, SeHitList *hits) {
    CGFloat ox = l.panel.origin.x + l.image.origin.x, oy = l.panel.origin.y + l.image.origin.y;
    for (NSUInteger i = 0; i < marks.count; i++) {
        SeMark *m = marks[i];
        if (m.tool != SE_TOOL_ARROW || m.points.count == 0 || m.comment.length == 0) continue;
        if (st->popup == SE_POPUP_COMMENT && st->commentMarkIdx == (NSInteger)i) continue;
        CGPoint t = m.points[0].pointValue;
        if (!CGRectContainsPoint(CGRectInset(l.viewport, -0.5, -0.5), t)) continue;
        CGPoint p = CGPointMake(ox + (t.x - l.viewport.origin.x) * l.fit, oy + (t.y - l.viewport.origin.y) * l.fit);
        if (ctx) {
            hg_glow(ctx, p.x, p.y + 0.5, 10.0, 0x000000, 0.46);
            hg_fill(ctx, CGRectMake(p.x - 6, p.y - 6, 12, 12), 6, hg_white(1.0));
            hg_fill(ctx, CGRectMake(p.x - 4, p.y - 4, 8, 8), 4, hg_rgba(m.style.color, 1.0));
        }
        se_hit_add(hits, CGRectMake(p.x - 14, p.y - 14, 28, 28), SE_HIT_PIN_BASE + (int)i, YES, YES);
    }
}

static inline CGFloat se_dist_seg(CGPoint p, CGPoint a, CGPoint b) {
    CGFloat vx = b.x - a.x, vy = b.y - a.y, l2 = vx * vx + vy * vy;
    if (l2 <= 1e-6) return hypot(p.x - a.x, p.y - a.y);
    CGFloat t = fmin(fmax(((p.x - a.x) * vx + (p.y - a.y) * vy) / l2, 0.0), 1.0);
    return hypot(p.x - (a.x + vx * t), p.y - (a.y + vy * t));
}
static inline NSInteger se_hit_test_marks(NSArray<SeMark *> *marks, CGPoint pt, CGFloat scale) {
    CGFloat pad = 7.0 * scale;
    for (NSInteger i = (NSInteger)marks.count - 1; i >= 0; i--) {
        SeMark *m = marks[(NSUInteger)i]; if (m.points.count == 0) continue;
        if (m.tool == SE_TOOL_LINE || m.tool == SE_TOOL_ARROW) {
            if (se_dist_seg(pt, m.points.firstObject.pointValue, m.points.lastObject.pointValue) <= pad + m.style.size * scale * 0.5) return i;
        } else if (m.tool == SE_TOOL_PEN) {
            if (m.points.count == 1 && hypot(pt.x - m.points[0].pointValue.x, pt.y - m.points[0].pointValue.y) <= pad) return i;
            for (NSUInteger k = 1; k < m.points.count; k++)
                if (se_dist_seg(pt, m.points[k-1].pointValue, m.points[k].pointValue) <= pad + m.style.size * scale * 0.5) return i;
        } else if (CGRectContainsPoint(CGRectInset([m boundsWithScale:scale], -pad, -pad), pt)) return i;
    }
    return -1;
}
static inline int se_hit_crop_handle(CGRect crop, CGPoint pt, CGFloat fit) {
    CGFloat r = 10.0 / fmax(fit, 0.05), x0 = crop.origin.x, y0 = crop.origin.y, x1 = CGRectGetMaxX(crop), y1 = CGRectGetMaxY(crop), xm = (x0+x1)*0.5, ym = (y0+y1)*0.5;
    CGPoint pts[8] = {{x0,y0},{xm,y0},{x1,y0},{x1,ym},{x1,y1},{xm,y1},{x0,y1},{x0,ym}};
    for (int i = 0; i < 8; i++) if (fabs(pt.x - pts[i].x) <= r && fabs(pt.y - pts[i].y) <= r) return i;
    return CGRectContainsPoint(crop, pt) ? 8 : -1;
}
static inline int se_hit_mark_handle(SeMark *m, CGPoint pt, CGFloat fit, CGFloat scale) {
    if (!m) return -1;
    CGFloat reach = 8.0 / fmax(fit, 0.05);
    if (m.tool == SE_TOOL_SHAPE || m.tool == SE_TOOL_REDACT || m.tool == SE_TOOL_SPOTLIGHT) {
        CGRect r = [m boundsWithScale:scale];
        CGPoint cs[4] = {{r.origin.x,r.origin.y},{CGRectGetMaxX(r),r.origin.y},{CGRectGetMaxX(r),CGRectGetMaxY(r)},{r.origin.x,CGRectGetMaxY(r)}};
        for (int i = 0; i < 4; i++) if (fabs(pt.x - cs[i].x) <= reach && fabs(pt.y - cs[i].y) <= reach) return i;
    } else if (m.tool == SE_TOOL_LINE || m.tool == SE_TOOL_ARROW) {
        if (hypot(pt.x - m.points.firstObject.pointValue.x, pt.y - m.points.firstObject.pointValue.y) <= reach) return 0;
        if (hypot(pt.x - m.points.lastObject.pointValue.x, pt.y - m.points.lastObject.pointValue.y) <= reach) return 1;
    }
    return -1;
}

static inline NSData *se_export_flattened(CGImageRef base, CGFloat scale, NSArray<SeMark *> *marks,
                                          uint8_t dim, BOOL hasCrop, CGRect crop, BOOL isJPEG, NSData **outTIFF) {
    if (!base) return nil;
    size_t bw = CGImageGetWidth(base), bh = CGImageGetHeight(base);
    CGRect full = CGRectMake(0, 0, (CGFloat)bw, (CGFloat)bh);
    CGRect vp = (hasCrop && crop.size.width >= 1 && crop.size.height >= 1) ? CGRectIntersection(full, crop) : full;
    size_t ow = (size_t)fmax(1.0, llround(vp.size.width)), oh = (size_t)fmax(1.0, llround(vp.size.height));
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(NULL, bw, bh, 8, bw * 4, cs, kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(cs);
    if (!ctx) return nil;
    CGContextDrawImage(ctx, full, base);
    CGContextTranslateCTM(ctx, 0, (CGFloat)bh); CGContextScaleCTM(ctx, 1.0, -1.0);
    for (SeMark *m in marks) {
        CGImageRef cur = (m.tool == SE_TOOL_REDACT && (m.style.redaction == SE_REDACT_PIXELATE || m.style.redaction == SE_REDACT_SMOOTH))
            ? CGBitmapContextCreateImage(ctx) : NULL;
        se_draw_mark(ctx, m, cur ?: base, full.size, 1.0, scale, dim);
        if (cur) CGImageRelease(cur);
    }
    CGImageRef flat = CGBitmapContextCreateImage(ctx); CGContextRelease(ctx);
    if (!flat) return nil;
    CGImageRef outImg = (ow != bw || oh != bh)
        ? CGImageCreateWithImageInRect(flat, CGRectMake(floor(vp.origin.x), floor(vp.origin.y), (CGFloat)ow, (CGFloat)oh))
        : CGImageRetain(flat);
    CGImageRelease(flat);
    if (!outImg) return nil;
    NSMutableData *data = [NSMutableData data];
    CGImageDestinationRef dst = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)data,
        (__bridge CFStringRef)(isJPEG ? UTTypeJPEG.identifier : UTTypePNG.identifier), 1, NULL);
    if (dst) { CGImageDestinationAddImage(dst, outImg, NULL); CGImageDestinationFinalize(dst); CFRelease(dst); }
    if (outTIFF) {
        NSMutableData *td = [NSMutableData data];
        CGImageDestinationRef tdst = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)td, (__bridge CFStringRef)UTTypeTIFF.identifier, 1, NULL);
        if (tdst) { CGImageDestinationAddImage(tdst, outImg, NULL); CGImageDestinationFinalize(tdst); CFRelease(tdst); }
        *outTIFF = td.length ? td : nil;
    }
    CGImageRelease(outImg);
    return data.length ? data : nil;
}

static inline NSData *se_read_regular_file(const char *path, size_t max_bytes) {
    if (!path || !path[0]) return nil;
    size_t plen = strlen(path);
    if (plen >= SE_PATH_MAX || path[plen - 1] == '/') return nil;
    char copy[SE_PATH_MAX]; memcpy(copy, path, plen + 1);
    char *sl = strrchr(copy, '/');
    const char *dir = sl ? (sl == copy ? "/" : copy) : ".", *base = sl ? sl + 1 : copy;
    if (!base[0] || !strcmp(base, ".") || !strcmp(base, "..")) return nil;
    if (sl && sl != copy) *sl = '\0';
    int pfd = open(dir, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (pfd < 0) return nil;
    int fd = openat(pfd, base, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK);
    close(pfd);
    if (fd < 0) return nil;
    struct stat st;
    if (fstat(fd, &st) != 0 || !S_ISREG(st.st_mode) || st.st_size <= 0 || (uint64_t)st.st_size > max_bytes) { close(fd); return nil; }
    size_t sz = (size_t)st.st_size, off = 0;
    uint8_t *buf = (uint8_t *)malloc(sz);
    if (!buf) { close(fd); return nil; }
    for (;;) {
        uint8_t extra = 0;
        ssize_t n = read(fd, (off < sz) ? (buf + off) : &extra, (off < sz) ? (sz - off) : 1u);
        if (n > 0) { if (off >= sz) { free(buf); close(fd); return nil; } off += (size_t)n; continue; }
        if (n == 0) break;
        if (errno == EINTR) continue;
        free(buf); close(fd); return nil;
    }
    close(fd);
    return off ? [NSData dataWithBytesNoCopy:buf length:off freeWhenDone:YES] : (free(buf), (NSData *)nil);
}
static inline CGImageRef se_load_cgimage(const char *path) CF_RETURNS_RETAINED {
    NSData *data = se_read_regular_file(path, (size_t)SE_MAX_FILE_BYTES);
    if (!data) return NULL;
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
    if (!src || CGImageSourceGetCount(src) == 0) { if (src) CFRelease(src); return NULL; }
    CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(src, 0, NULL);
    NSInteger orient = 1, pw = 0, ph = 0;
    if (props) {
        NSNumber *on = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyOrientation);
        NSNumber *wn = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyPixelWidth);
        NSNumber *hn = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyPixelHeight);
        if (on) orient = on.integerValue;
        if (wn) pw = wn.integerValue;
        if (hn) ph = hn.integerValue;
        CFRelease(props);
    }
    if (pw <= 0 || ph <= 0 || pw > 16384 || ph > 16384) { CFRelease(src); return NULL; }
    CGImageRef img = (orient > 1 && orient <= 8)
        ? CGImageSourceCreateThumbnailAtIndex(src, 0, (__bridge CFDictionaryRef)@{
            (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
            (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
            (__bridge NSString *)kCGImageSourceShouldCacheImmediately: @YES,
            (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(pw > ph ? pw : ph) })
        : CGImageSourceCreateImageAtIndex(src, 0, NULL);
    CFRelease(src);
    if (img && (CGImageGetWidth(img) == 0 || CGImageGetHeight(img) == 0)) { CGImageRelease(img); return NULL; }
    return img;
}
#endif // HEX_SHOT_EDITOR_RENDER_H