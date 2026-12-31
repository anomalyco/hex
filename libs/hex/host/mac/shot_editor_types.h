// Screenshot Editor v4: shared types, enums, constants, palette, hit list,
// value objects, and cross-header contract (single-TU, all symbols prefixed se_/Se/HexSe).
//
// Import chain:
//   shot_editor_types.h -> shot_editor_arrow.h -> shot_editor_render.h
//     -> shot_editor_toolbar.h -> shot_editor_bottom.h -> shot_editor_sidebar.h
//     -> shot_editor_popups.h -> shot_editor_glass.h -> shot_editor_text.h
//     -> shot_editor_input.h -> shot_editor_mac.m
#ifndef HEX_SHOT_EDITOR_TYPES_H
#define HEX_SHOT_EDITOR_TYPES_H

#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import "hex_glass_kit.h"
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define SE_MAX_FILE_BYTES (64ULL * 1024ULL * 1024ULL)
#define SE_PATH_MAX 4096
#define SE_MAX_TEXT_UTF16 500

typedef NS_ENUM(NSInteger, SeTool) {
    SE_TOOL_SELECT = 0, SE_TOOL_PEN, SE_TOOL_LINE, SE_TOOL_ARROW, SE_TOOL_SHAPE,
    SE_TOOL_HIGHLIGHT, SE_TOOL_SPOTLIGHT, SE_TOOL_REDACT, SE_TOOL_TEXT, SE_TOOL_CROP,
};
#define SE_TOOL_COUNT 10

typedef NS_ENUM(NSInteger, SeShape) {
    SE_SHAPE_RECT = 0, SE_SHAPE_ROUNDED, SE_SHAPE_ELLIPSE,
};
typedef NS_ENUM(NSInteger, SeTextStyle) {
    SE_TS_STANDARD = 0, SE_TS_ROUNDED, SE_TS_OUTLINED, SE_TS_MONO,
    SE_TS_LABEL, SE_TS_MONO_LABEL, SE_TS_PILL,
};
typedef NS_ENUM(NSInteger, SeRedactMode) {
    SE_REDACT_PIXELATE = 0, SE_REDACT_SECURE, SE_REDACT_SMOOTH, SE_REDACT_BLACK,
};
typedef NS_ENUM(NSInteger, SeArrowKind) {
    SE_ARROW_STRAIGHT = 0, SE_ARROW_CURVED, SE_ARROW_ELBOW,
};
typedef NS_ENUM(NSInteger, SeArrowCap) {
    SE_CAP_NONE = 0, SE_CAP_CHEVRON, SE_CAP_TRIANGLE, SE_CAP_DOT,
};
typedef NS_ENUM(NSInteger, SeZoomMode) {
    SE_ZOOM_FIT = 0, SE_ZOOM_MANUAL,
};
typedef NS_ENUM(NSInteger, SeSendStatus) {
    SE_SEND_IDLE = 0, SE_SEND_LOADING = 1, SE_SEND_READY = 2, SE_SEND_EMPTY = 3,
    SE_SEND_DISCONNECTED = 4, SE_SEND_SENDING = 5, SE_SEND_SENT = 6, SE_SEND_FAILED = 7,
};
typedef NS_ENUM(NSInteger, SePickerKind) {
    SE_PK_COLOR = 0, SE_PK_WIDTH, SE_PK_SHAPE, SE_PK_SPOTLIGHT,
    SE_PK_MASK, SE_PK_OPACITY, SE_PK_BACKGROUND, SE_PK_FONT, SE_PK_TEXT,
    SE_PK_ARROW, SE_PK_COUNT,
};
typedef NS_ENUM(NSInteger, SePopupKind) {
    SE_POPUP_NONE = 0, SE_POPUP_PICKER, SE_POPUP_COMMENT,
    SE_POPUP_SEND, SE_POPUP_ZOOM, SE_POPUP_SHORTCUTS,
};
typedef NS_ENUM(NSInteger, SeIconId) {
    SE_IC_SELECT = 0, SE_IC_PEN, SE_IC_LINE, SE_IC_ARROW, SE_IC_BOX,
    SE_IC_HIGHLIGHT, SE_IC_SPOTLIGHT, SE_IC_REDACT, SE_IC_TEXT, SE_IC_CROP,
    SE_IC_UNDO, SE_IC_REDO, SE_IC_SEND, SE_IC_COPY, SE_IC_MORE,
    SE_IC_CHEVRON_DOWN, SE_IC_CHECK, SE_IC_TRASH, SE_IC_COMMENT, SE_IC_ARROW_UP,
    SE_IC_SH_RECT, SE_IC_SH_RECT_F, SE_IC_SH_ROUND, SE_IC_SH_ROUND_F,
    SE_IC_SH_OVAL, SE_IC_SH_OVAL_F, SE_IC_MK_PIXELATE, SE_IC_MK_SECURE, SE_IC_MK_SMOOTH, SE_IC_MK_BLACK,
    SE_IC_SAVE, SE_IC_CHEVRON_RIGHT, SE_IC_RESET, SE_IC_LIST, SE_IC_PIN, SE_IC_FOLDER, SE_IC_CLOSE, SE_IC_SEARCH,
    SE_IC_SIDEBAR_LEFT, SE_IC_HELP, SE_IC_MIC, SE_IC_OPENCODE, SE_IC_IMAGE,
    SE_IC_ARROW_STRAIGHT, SE_IC_ARROW_CURVED, SE_IC_ARROW_ELBOW,
    SE_IC_CAP_NONE,
    SE_IC_CAP_CHEVRON_S, SE_IC_CAP_CHEVRON_E,
    SE_IC_CAP_TRI_S, SE_IC_CAP_TRI_E,
    SE_IC_CAP_DOT_S, SE_IC_CAP_DOT_E,
};

// Glass plates in bottom-to-top z-order (SE_POPOVER is placed after SE_PLATE_COUNT in shot_editor_glass.h).
// Copy stays HG_SOLID painted directly in HexShotEditorView's drawRect:.
enum {
    SE_PLATE_SIDEBAR = 0,
    SE_PLATE_CLOSE,
    SE_PLATE_MARKS_BTN,
    SE_PLATE_TOOLS,
    SE_PLATE_OPTIONS,
    SE_PLATE_SAVE,
    SE_PLATE_SHORTCUTS,
    SE_PLATE_TRASH,
    SE_PLATE_CLEAR,
    SE_PLATE_ZOOM,
    SE_PLATE_HISTORY,
    SE_PLATE_PIN,
    SE_PLATE_NARRATE,
    SE_PLATE_SEND,
    SE_PLATE_COUNT,
};

// Disjoint hit-test tag ranges (SE_MAX_MARKS = 1024).
enum {
    SE_HIT_NONE = 0,
    SE_HIT_TOOL_BASE = 100,       // 100..109
    SE_HIT_PICKER_BASE = 200,     // 200..209
    SE_HIT_TOGGLE_FILL = 220,
    SE_HIT_TOGGLE_COMMENT = 221,
    SE_HIT_SLIDER = 222,
    SE_HIT_CROP_RESET = 223,
    SE_HIT_CROP_DONE = 224,
    SE_HIT_UNDO = 230,
    SE_HIT_REDO = 231,
    SE_HIT_SEND = 232,
    SE_HIT_COPY = 233,
    SE_HIT_CLOSE = 234,
    SE_HIT_MARKS_TOGGLE = 235,
    SE_HIT_SAVE = 236,
    SE_HIT_SHORTCUTS = 237,
    SE_HIT_TRASH = 238,
    SE_HIT_CLEAR = 239,
    SE_HIT_ZOOM = 240,
    SE_HIT_PIN = 241,
    SE_HIT_NARRATE = 242,
    SE_HIT_SIDEBAR_CLOSE = 243,
    SE_HIT_POPUP_CLOSE = 244,
    SE_HIT_SIDEBAR_SHELL = 245,
    SE_HIT_POPUP_SHELL = 400,
    SE_HIT_CHOICE_BASE = 500,     // 500..599
    SE_HIT_COMMENT_DELETE = 600,
    SE_HIT_COMMENT_SAVE = 601,
    SE_HIT_ZOOM_IN = 620,
    SE_HIT_ZOOM_OUT = 621,
    SE_HIT_ZOOM_FIT = 622,
    SE_HIT_ZOOM_50 = 623,
    SE_HIT_ZOOM_100 = 624,
    SE_HIT_ZOOM_200 = 625,
    SE_HIT_ZOOM_400 = 626,
    SE_HIT_ARROW_KIND_BASE = 640,  // 640..642 (SeArrowKind)
    SE_HIT_ARROW_START_BASE = 650, // 650..653 (SeArrowCap)
    SE_HIT_ARROW_END_BASE = 660,   // 660..663 (SeArrowCap)
    SE_HIT_MARK_PICK_BASE = 1000,  // 1000..2023
    SE_HIT_MARK_DEL_BASE = 2500,   // 2500..3523
    SE_HIT_SEND_ROW_BASE = 4000,   // 4000..4499
    SE_HIT_SEND_INPUT = 4500,
    SE_HIT_PIN_BASE = 5000,        // 5000..6023
};

// Host bridge config flags & event codes (must match src/host/shot_editor.blood).
enum {
    SE_CFG_COPY_CLOSES = 1,
    SE_CFG_CONFIRM_DELETE = 2,
    SE_CFG_NARRATE_AVAIL = 4,
};
enum {
    SE_EVT_NONE = 0,
    SE_EVT_REQUEST_SESSIONS = 1,
    SE_EVT_SEND_SESSION = 2,
    SE_EVT_DELETE_FILE = 3,
    SE_EVT_COPIED = 4,
    SE_EVT_NARRATE = 5,
    SE_EVT_SAVED = 6,
    SE_EVT_CLOSED = 7,
};
enum {
    SE_SEND_ACT_COPY = 1, SE_SEND_ACT_SAVE_AS, SE_SEND_ACT_PIN, SE_SEND_ACT_REVEAL, SE_SEND_ACT_SESSION,
};

// Special handle indices returned by se_hit_handle:
//   0..3 = corners (Shape/Redact/Spotlight/Image)
//   0, 1 = endpoints (Line/Arrow), 2 = midpoint/bend handle (Arrow)
//   10 = left maxWidth pill, 11 = right maxWidth pill (Text)
enum {
    SE_HANDLE_ARROW_BEND = 2,
    SE_HANDLE_TEXT_LEFT = 10,
    SE_HANDLE_TEXT_RIGHT = 11,
};

// Pieces of glass 38 high with round 28 pt buttons, an even 5 pt in from every edge.
static const CGFloat SE_PAD = 10.0, SE_GAP = 10.0, SE_MIN_W = 560.0, SE_MARKUP_W = 1088.0;
static const CGFloat SE_TOOLS_H = 38.0, SE_PLATE_IN = 5.0, SE_PLATE_GAP = 8.0, SE_ROW_COMPACT = 28.0, SE_ITEM_H = 28.0;
static const CGFloat SE_MARGIN = 48.0, SE_CROP_PAD = 12.0, SE_PANEL_RADIUS = 29.0, SE_INNER_RADIUS = 8.0;
static const CGFloat SE_OPT_GAP = 2.0, SE_LIST_W = 320.0, SE_LIST_ROW_H = 32.0;
static const CGFloat SE_SIDEBAR_W = 248.0, SE_SIDEBAR_OVERLAY_W = 640.0, SE_SIDEBAR_HEAD_H = 38.0;
static const CGFloat SE_ZOOM_POP_W = 236.0, SE_ARROW_POP_W = 212.0, SE_POP_GAP = 6.0;
static const CGFloat SE_SUBROW_GAP = 6.0, SE_SEND_VISIBLE_ROWS = 5.0;
static const CGFloat SE_SLIDER_W = 108.0, SE_SLIDER_KNOB = 14.0, SE_HANDLE_SIZE = 9.0;
static const CGFloat SE_TOOLS_W = SE_TOOL_COUNT * 28.0 + 10.0;
static const CGFloat SE_ZOOM_MIN = 0.25, SE_ZOOM_MAX = 4.0, SE_TINY_SHOT_PT = 280.0;
static const CGFloat SE_TEXT_MIN_W_PT = 60.0;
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
typedef struct { BOOL dark; SeRgba window, plate, edge; } SePal;
static inline SePal se_palette(BOOL dark) {
    if (dark) return (SePal){ YES, {0x1c1c1e, 1}, {0xffffff, 0.09}, {0xffffff, 0.14} };
    return (SePal){ NO, {0xf3f3f6, 1}, {0xffffff, 0.9}, {0x000000, 0.10} };
}
static inline SeRgba se_rgba(uint32_t hex, CGFloat a) { return (SeRgba){ hex, a }; }
static inline NSColor *se_nscolor(SeRgba c) {
    return [NSColor colorWithSRGBRed:((c.hex >> 16) & 255) / 255.0
                               green:((c.hex >> 8) & 255) / 255.0
                                blue:(c.hex & 255) / 255.0
                               alpha:c.a];
}
static inline void se_set_fill(CGContextRef ctx, SeRgba c) {
    CGContextSetFillColorWithColor(ctx, se_nscolor(c).CGColor);
}
static inline void se_set_stroke(CGContextRef ctx, SeRgba c) {
    CGContextSetStrokeColorWithColor(ctx, se_nscolor(c).CGColor);
}
static inline void se_add_rrect(CGContextRef ctx, CGRect r, CGFloat rad) {
    if (r.size.width <= 0.0 || r.size.height <= 0.0) return;
    CGFloat rr = fmin(fmax(rad, 0.0), 0.5 * fmin(r.size.width, r.size.height));
    if (rr <= 0.01) { CGContextAddRect(ctx, r); return; }
    CGPathRef p = CGPathCreateWithRoundedRect(r, rr, rr, NULL);
    CGContextAddPath(ctx, p);
    CGPathRelease(p);
}
static inline void se_fill_rrect(CGContextRef ctx, CGRect r, CGFloat rad, SeRgba c) {
    CGContextBeginPath(ctx);
    se_add_rrect(ctx, r, rad);
    se_set_fill(ctx, c);
    CGContextFillPath(ctx);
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
static inline CGSize se_measure_text_block(NSString *s, SeTextStyle ts, CGFloat fsz, CGFloat maxWidthPx) {
    NSFont *f = se_mark_font(ts, fsz);
    CGFloat lineH = ceil(fmax(fsz * 1.25, f.ascender - f.descender + f.leading));
    if (!s.length) return CGSizeMake(ceil(fsz * 0.6), lineH);
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
    ps.lineBreakMode = maxWidthPx > 1.0 ? NSLineBreakByWordWrapping : NSLineBreakByClipping;
    NSDictionary *attrs = @{ NSFontAttributeName: f, NSParagraphStyleAttributeName: ps };
    CGFloat wrapW = maxWidthPx > 1.0 ? maxWidthPx : 100000.0;
    NSString *probe = [s hasSuffix:@"\n"] ? [s stringByAppendingString:@" "] : s;
    CGRect br = [probe boundingRectWithSize:CGSizeMake(wrapW, 100000.0)
                                    options:NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingUsesFontLeading
                                 attributes:attrs];
    CGFloat w = ceil(fmax(br.size.width, fsz * 0.4));
    if (maxWidthPx > 1.0) w = fmin(w, ceil(maxWidthPx));
    return CGSizeMake(w, ceil(fmax(br.size.height, lineH)));
}
static inline CGFloat se_clamp_dpi_scale(CGFloat s) {
    if (!isfinite(s) || s <= 0.0) return 2.0;
    return fmin(fmax(s, 1.0), 8.0);
}

// ---- Hit list ----
#define SE_MAX_HITS 512
typedef struct { CGRect rect; int tag; BOOL enabled, pointer; } SeHit;
typedef struct { SeHit items[SE_MAX_HITS]; int count; } SeHitList;
static inline void se_hit_add(SeHitList *h, CGRect r, int tag, BOOL en, BOOL ptr) {
    if (h && h->count < SE_MAX_HITS && !CGRectIsEmpty(r)) h->items[h->count++] = (SeHit){ r, tag, en, ptr };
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
    for (int i = h ? h->count - 1 : -1; i >= 0; i--) {
        if (h->items[i].tag == SE_HIT_POPUP_SHELL && CGRectContainsPoint(h->items[i].rect, p)) return YES;
    }
    return NO;
}
static inline BOOL se_hit_in_sidebar(const SeHitList *h, CGPoint p) {
    for (int i = h ? h->count - 1 : -1; i >= 0; i--) {
        if (h->items[i].tag == SE_HIT_SIDEBAR_SHELL && CGRectContainsPoint(h->items[i].rect, p)) return YES;
    }
    return NO;
}

// ---- Model structs & ObjC value objects ----
typedef struct {
    uint32_t color;
    uint16_t size;
    SeShape shape;
    SeTextStyle text;
    uint8_t opacity, bgOpacity, strength;
    SeRedactMode redaction;
    BOOL filled;
    SeArrowKind arrowKind;
    SeArrowCap arrowStartCap, arrowEndCap;
} SeStyle;

static inline SeStyle se_style_default(void) {
    return (SeStyle){
        SE_PALETTE[1], 4, SE_SHAPE_RECT, SE_TS_STANDARD, 40, 100, 40,
        SE_REDACT_BLACK, NO, SE_ARROW_STRAIGHT, SE_CAP_NONE, SE_CAP_CHEVRON,
    };
}
static inline SeStyle se_style_highlight(void) {
    SeStyle s = se_style_default();
    s.color = SE_HIGHLIGHTERS[0];
    return s;
}
static inline SeStyle se_style_text(void) {
    SeStyle s = se_style_default();
    s.size = 24;
    return s;
}
static inline BOOL se_text_is_backed(SeTextStyle t) {
    return t == SE_TS_LABEL || t == SE_TS_MONO_LABEL || t == SE_TS_PILL;
}
static inline NSString *se_tool_name(SeTool t) {
    static NSString *const k[] = {
        @"Select", @"Pen", @"Line", @"Arrow", @"Shape",
        @"Highlight", @"Spotlight", @"Redact", @"Text", @"Crop",
    };
    return (t >= 0 && t < SE_TOOL_COUNT) ? k[t] : @"";
}
static inline NSString *se_shape_name(SeShape s) {
    return s == SE_SHAPE_ROUNDED ? @"Rounded" : (s == SE_SHAPE_ELLIPSE ? @"Ellipse" : @"Rectangle");
}
static inline NSString *se_arrow_kind_name(SeArrowKind k) {
    return k == SE_ARROW_CURVED ? @"Curved" : (k == SE_ARROW_ELBOW ? @"Elbow" : @"Straight");
}
static inline NSString *se_redact_name(SeRedactMode m) {
    static NSString *const k[] = { @"Pixelate", @"Blur (secure)", @"Blur (smooth)", @"Black Out" };
    return (m >= 0 && m <= SE_REDACT_BLACK) ? k[m] : @"Black Out";
}
static inline NSString *se_text_style_name(SeTextStyle t) {
    static NSString *const k[] = { @"Standard", @"Rounded", @"Outlined", @"Mono", @"Label", @"Mono label", @"Pill" };
    return (t >= 0 && t <= SE_TS_PILL) ? k[t] : @"Standard";
}
static inline NSString *se_opacity_name(uint8_t v) {
    switch (v) {
        case 20: return @"Faint";
        case 40: return @"Light";
        case 60: return @"Medium";
        case 80: return @"Strong";
        case 100: return @"Full";
        default: return [NSString stringWithFormat:@"%u%%", v];
    }
}

@interface SeMark : NSObject <NSCopying>
@property (nonatomic) SeTool tool;
@property (nonatomic) BOOL isImage;
@property (nonatomic, strong) NSImage *image;
@property (nonatomic, strong) NSMutableArray<NSValue *> *points;
@property (nonatomic) SeStyle style;
@property (nonatomic) CGFloat bend;     // chord-local offset in shot px (Arrow)
@property (nonatomic) CGFloat maxWidth; // wrap width in shot px, 0 = auto (Text)
@property (nonatomic, copy) NSString *text, *comment;
+ (instancetype)markWithTool:(SeTool)tool at:(CGPoint)pt style:(SeStyle)style;
+ (instancetype)markWithTool:(SeTool)tool from:(CGPoint)a to:(CGPoint)b style:(SeStyle)style;
+ (instancetype)imageMark:(NSImage *)img rect:(CGRect)rectPx;
- (CGRect)boundsWithScale:(CGFloat)scale;
@end
@implementation SeMark
+ (instancetype)markWithTool:(SeTool)tool at:(CGPoint)pt style:(SeStyle)style {
    SeMark *m = [[SeMark alloc] init];
    m.tool = tool;
    m.style = style;
    m.text = @"";
    m.comment = @"";
    m.points = [NSMutableArray arrayWithObject:[NSValue valueWithPoint:pt]];
    if (tool != SE_TOOL_PEN && tool != SE_TOOL_TEXT) [m.points addObject:[NSValue valueWithPoint:pt]];
    return m;
}
+ (instancetype)markWithTool:(SeTool)tool from:(CGPoint)a to:(CGPoint)b style:(SeStyle)style {
    SeMark *m = [self markWithTool:tool at:a style:style];
    if (m.points.count >= 2) m.points[1] = [NSValue valueWithPoint:b];
    else [m.points addObject:[NSValue valueWithPoint:b]];
    return m;
}
+ (instancetype)imageMark:(NSImage *)img rect:(CGRect)rectPx {
    SeMark *m = [[SeMark alloc] init];
    m.tool = SE_TOOL_SELECT;
    m.isImage = YES;
    m.image = img;
    m.style = se_style_default();
    m.text = @"";
    m.comment = @"";
    CGPoint a = rectPx.origin;
    CGPoint b = CGPointMake(CGRectGetMaxX(rectPx), CGRectGetMaxY(rectPx));
    m.points = [NSMutableArray arrayWithObjects:[NSValue valueWithPoint:a], [NSValue valueWithPoint:b], nil];
    return m;
}
- (id)copyWithZone:(NSZone *)zone {
    SeMark *c = [[SeMark allocWithZone:zone] init];
    c.tool = _tool;
    c.isImage = _isImage;
    c.image = _image;
    c.style = _style;
    c.bend = _bend;
    c.maxWidth = _maxWidth;
    c.text = [_text copy];
    c.comment = [_comment copy];
    c.points = [_points mutableCopy];
    return c;
}
- (CGRect)boundsWithScale:(CGFloat)scale {
    if (_points.count == 0) return CGRectZero;
    if (!_isImage && _tool == SE_TOOL_TEXT) {
        CGPoint p = _points[0].pointValue;
        CGFloat fsz = (CGFloat)_style.size * scale;
        CGSize sz = se_measure_text_block(_text, _style.text, fsz, _maxWidth);
        if (se_text_is_backed(_style.text) && _text.length) {
            CGFloat px = fsz * (_style.text == SE_TS_PILL ? 0.56 : 0.32);
            CGFloat py = fsz * 0.15;
            return CGRectMake(p.x - px, p.y - py, sz.width + 2.0 * px, sz.height + 2.0 * py);
        }
        return CGRectMake(p.x, p.y, sz.width, sz.height);
    }
    CGPoint p0 = _points[0].pointValue;
    CGFloat x0 = p0.x, y0 = p0.y, x1 = p0.x, y1 = p0.y;
    for (NSValue *v in _points) {
        CGPoint p = v.pointValue;
        x0 = fmin(x0, p.x);
        y0 = fmin(y0, p.y);
        x1 = fmax(x1, p.x);
        y1 = fmax(y1, p.y);
    }
    if (!_isImage && _tool == SE_TOOL_ARROW && _points.count >= 2 && fabs(_bend) > 0.5) {
        CGPoint a = _points[0].pointValue, b = _points[1].pointValue;
        CGFloat dx = b.x - a.x, dy = b.y - a.y, len = hypot(dx, dy);
        if (len > 0.5) {
            CGFloat mx = 0.5 * (a.x + b.x) - (dy / len) * _bend;
            CGFloat my = 0.5 * (a.y + b.y) + (dx / len) * _bend;
            x0 = fmin(x0, mx);
            y0 = fmin(y0, my);
            x1 = fmax(x1, mx);
            y1 = fmax(y1, my);
        }
    }
    return CGRectMake(x0, y0, x1 - x0, y1 - y0);
}
@end

@interface SeUndoEntry : NSObject
@property (nonatomic, strong) NSArray<SeMark *> *marks;
@property (nonatomic) BOOL hasCrop;
@property (nonatomic) CGRect crop;
@property (nonatomic) uint8_t dim;
@property (nonatomic) NSInteger selectedIdx;
@end
@implementation SeUndoEntry @end

@interface SeSendRow : NSObject
@property (nonatomic, copy) NSString *sessionId, *title, *folder;
@property (nonatomic) NSInteger actionId;
@property (nonatomic) BOOL busy;
+ (instancetype)row:(NSString *)title folder:(NSString *)folder action:(NSInteger)act;
+ (instancetype)session:(NSString *)sid title:(NSString *)title folder:(NSString *)folder busy:(BOOL)busy;
@end
@implementation SeSendRow
+ (instancetype)row:(NSString *)title folder:(NSString *)folder action:(NSInteger)act {
    SeSendRow *r = [[SeSendRow alloc] init];
    r.sessionId = @"";
    r.title = title ?: @"";
    r.folder = folder ?: @"";
    r.actionId = act;
    return r;
}
+ (instancetype)session:(NSString *)sid title:(NSString *)title folder:(NSString *)folder busy:(BOOL)busy {
    SeSendRow *r = [self row:title folder:folder action:SE_SEND_ACT_SESSION];
    r.sessionId = sid ?: @"";
    r.busy = busy;
    return r;
}
@end

// Pure-POD layout and state structs (no ObjC pointers under ARC).
typedef struct {
    CGRect panel, stage, image, copy, viewport, plate[SE_PLATE_COUNT];
    CGFloat cropPad, fit, baseFit, effZoom, scale, topGap, botGap, topReserve, botReserve;
    CGSize shotPx;
    NSInteger zoomPct, fitPct;
    BOOL showHistory, compactCopy, compactSave, compactMarks, compactClear, compactSend;
    BOOL optionsWrapped, sidebarOverlay, capped2x;
} SeLayout;

typedef struct {
    BOOL snapshotMode, dark, canUndo, canRedo, hasCrop, arrowComment, copiedFlash, savedFlash, hasWindow, isTyping;
    BOOL sidebarOpen, hasFile, confirmDelete, copyCloses, narrateAvailable, pinned, spaceHeld, dropHover;
    SeTool tool;
    SeStyle toolStyles[SE_TOOL_COUNT];
    SeStyle typingStyle;
    CGRect crop;
    uint8_t dim;
    SeZoomMode zoomMode;
    CGFloat zoom;         // logical zoom multiplier when zoomMode == SE_ZOOM_MANUAL (1.0 = 100% logical size)
    CGPoint pan;          // offset in view points from centered position
    CGFloat shotScale;    // clamped 1..8 DPI scale (px per logical pt)
    CGFloat popupScrollY, sidebarScrollY, popupMaxScrollY, sidebarMaxScrollY;
    CGFloat typingMaxWidth;
    NSInteger selectedIdx, hoverTag, commentMarkIdx, editingTextIdx, sendSelected;
    SePopupKind popup;
    SePickerKind openPicker;
    SeSendStatus sendStatus;
    CGPoint typingAt;
    uint64_t renderGen;   // incremented whenever marks/crop/dim/image change (for redact cache)
} SeState;

static inline SeStyle se_active_style(const SeState *st, NSArray<SeMark *> *marks) {
    if (st->isTyping) return st->typingStyle;
    if (st->selectedIdx >= 0 && (NSUInteger)st->selectedIdx < marks.count) {
        SeMark *m = marks[(NSUInteger)st->selectedIdx];
        if (!m.isImage) return m.style;
    }
    return st->toolStyles[st->tool];
}
static inline SeTool se_active_tool(const SeState *st, NSArray<SeMark *> *marks) {
    if (st->isTyping) return SE_TOOL_TEXT;
    if (st->tool == SE_TOOL_SELECT && st->selectedIdx >= 0 && (NSUInteger)st->selectedIdx < marks.count) {
        SeMark *m = marks[(NSUInteger)st->selectedIdx];
        return m.isImage ? SE_TOOL_SELECT : m.tool;
    }
    return st->tool;
}

#endif // HEX_SHOT_EDITOR_TYPES_H
