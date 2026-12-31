#import "hex_host.h"
#import "hex_glass_kit.h"
#import <dispatch/dispatch.h>
#include <math.h>
#include <stdatomic.h>
#include <stdbool.h>

static void hud_on_main(dispatch_block_t block) {
    if ([NSThread isMainThread]) block();
    else dispatch_sync(dispatch_get_main_queue(), block);
}

static NSView *hex_make_hud_glass(NSRect frame, float tint_alpha, NSInteger style_val, NSView **out_rim) {
    if (out_rim) *out_rim = nil;
    if (@available(macOS 26.0, *)) {
        // Exact Apple kCACornerCurveContinuous hairline rim matching the system
        // glass squircle corner math to 0.000 px (zero circular-vs-squircle ridge).
        NSView *rim = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, frame.size.width, frame.size.height)];
        HgGlass g = hg_glass_make(YES, style_val, (CGFloat)tint_alpha, YES, rim);
        // Return nil without liquid glass so the Metal HUD keeps its own pre-26 fallback.
        if (!g.liquid || !g.view) return nil;
        if (!NSEqualRects(g.view.frame, frame)) g.view.frame = frame;
        rim.layer.cornerCurve = kCACornerCurveContinuous;
        rim.layer.borderWidth = 0.0;
        rim.layer.borderColor = NULL;
        hg_still(rim.layer);
        g.view.hidden = YES;
        g.view.alphaValue = 0.0;
        if (out_rim) *out_rim = rim;
        return g.view;
    }
    return nil;
}

static inline float hex_glass_radius(float r, float h) {
    return (isfinite(r) && r > 0.0f) ? r : h * 0.5f;
}

static void hex_apply_glass_pill(NSView *gv, NSView *rim, CGFloat root_h, BOOL flipped,
                                 float x, float y, float w, float h, float r, float a, bool cr_changed) {
    if (!gv) return;
    CGFloat ny = flipped ? (CGFloat)y : (root_h - (CGFloat)(y + h));
    NSRect target = NSMakeRect((CGFloat)x, ny, (CGFloat)w, (CGFloat)h);
    if (gv.hidden) gv.hidden = NO;
    NSRect cur = gv.frame;
    BOOL frame_moved = cur.origin.x != target.origin.x || cur.origin.y != target.origin.y ||
                       cur.size.width != target.size.width || cur.size.height != target.size.height;
    if (frame_moved) gv.frame = target;
    CGFloat cr = (CGFloat)hex_glass_radius(r, h);
    if (cr_changed) hg_set(gv, @"cornerRadius", @(cr));
    if (rim && rim.layer) {
        NSRect rf = rim.frame;
        if (frame_moved || rf.size.width != (CGFloat)w || rf.size.height != (CGFloat)h)
            rim.frame = NSMakeRect(0, 0, (CGFloat)w, (CGFloat)h);
        if (cr_changed && rim.layer.cornerRadius != cr) rim.layer.cornerRadius = cr;
    }
    CGFloat ca = (a > 1.0f) ? 1.0 : (a < 0.0f ? 0.0 : (CGFloat)a);
    if (gv.alphaValue != ca) gv.alphaValue = ca;
}

// Slots 2*n and 2*n+1 are a row's pill and words. Main thread only.
// Reuse the first pair across mode switches; cache material separately from
// geometry so a 120 Hz frame never reinstalls the glass or changes its tint.
enum { HexGlassCount = 12 };
typedef struct {
    NSView *view;
    NSView *rim;
    CALayer *inset;
    uint64_t style, border_rgb;
    float tint, border_w, border_a, inset_pt, inset_a;
    float x, y, w, h, r, a;
    bool initialized, hidden;
} HexGlassSlot;
static HexGlassSlot hud_glass[HexGlassCount];
static bool g_extra_glass_hidden = true;

static inline bool hex_alpha_eq(float a, float b, float eps) {
    return ((a <= 0.0f) == (b <= 0.0f)) && ((a >= 1.0f) == (b >= 1.0f)) && fabsf(a - b) <= eps;
}

static inline bool glass_slot_unchanged(
    const HexGlassSlot *s, float x, float y, float w, float h, float r, float a,
    uint64_t style, float tint, float bw, float ba, float ipt, float ia, uint64_t rgb) {
    if (!s->initialized) return false;
    if (!(a > 0.005f && w > 1.0f && h > 1.0f && isfinite(x) && isfinite(y)))
        return s->hidden && (!s->view || s->view.hidden);
    if (s->hidden || !s->view || !s->view.superview) return false;
    float er = hex_glass_radius(r, h);
    return s->style == style && s->border_rgb == rgb &&
           hex_alpha_eq(s->tint, tint, 0.001f) &&
           fabsf(s->border_w - bw) <= 0.01f && hex_alpha_eq(s->border_a, ba, 0.001f) &&
           fabsf(s->inset_pt - ipt) <= 0.01f && hex_alpha_eq(s->inset_a, ia, 0.001f) &&
           fabsf(s->x - x) <= 0.01f && fabsf(s->y - y) <= 0.01f &&
           fabsf(s->w - w) <= 0.01f && fabsf(s->h - h) <= 0.01f &&
           fabsf(s->r - er) <= 0.01f && hex_alpha_eq(s->a, a, 0.001f);
}

static NSWindow *hud_window(void) {
    static __weak NSWindow *cached;
    NSWindow *w = cached;
    if (w) return w;
    for (NSWindow *candidate in NSApp.windows) {
        if ([candidate.title isEqualToString:@"Blood Hex HUD"]) {
            cached = candidate;
            return candidate;
        }
    }
    return nil;
}

static bool update_glass(NSView *root, unsigned index, float x, float y, float w, float h,
                         float radius, float alpha, uint64_t style, float tint_alpha,
                         float border_w, float border_a, float inset_pt, float inset_a, uint64_t border_rgb,
                         bool *out_changed) {
    if (!root || index >= HexGlassCount) return false;
    HexGlassSlot *slot = &hud_glass[index];
    bool hide = !(alpha > 0.005f && w > 1.0f && h > 1.0f && isfinite(x) && isfinite(y));
    if (hide) {
        if (slot->view && !slot->view.hidden) {
            slot->view.hidden = YES;
            if (out_changed) *out_changed = true;
        }
        slot->hidden = true;
        slot->initialized = true;
        return true;
    }
    if (slot->view.superview == root &&
        glass_slot_unchanged(slot, x, y, w, h, radius, alpha, style, tint_alpha, border_w, border_a, inset_pt, inset_a, border_rgb))
        return true;
    if (index >= 2) g_extra_glass_hidden = false;
    bool create = slot->view.superview != root;
    bool style_changed = create || slot->style != style;
    bool tint_changed = create || !hex_alpha_eq(slot->tint, tint_alpha, 0.001f);
    if (style_changed || tint_changed) {
        if (create) {
            NSView *metal = root.subviews.lastObject;
            if (!metal) return false;
            NSView *rim = nil;
            NSView *glass = hex_make_hud_glass(NSMakeRect(0, 0, w, h), tint_alpha, (NSInteger)style, &rim);
            if (!glass || !rim) return false;
            [root addSubview:glass positioned:NSWindowBelow relativeTo:metal];
            slot->view = glass;
            slot->rim = rim;
            slot->inset = nil;
        } else {
            if (style_changed) hg_set(slot->view, @"style", @(style));
            if (tint_changed) {
                NSColor *tint = tint_alpha > 0.0f ? hg_rgba(HG_SMOKE, (CGFloat)tint_alpha) : nil;
                hg_set(slot->view, @"tintColor", tint);
            }
        }
        slot->style = style;
        slot->tint = tint_alpha;
    }
    CALayer *outer = slot->rim.layer;
    if (create || slot->border_rgb != border_rgb || fabsf(slot->border_w - border_w) > 0.01f ||
        !hex_alpha_eq(slot->border_a, border_a, 0.001f)) {
        outer.borderWidth = border_w;
        outer.borderColor = hg_rgba((uint32_t)border_rgb, (CGFloat)border_a).CGColor;
        slot->border_rgb = border_rgb;
        slot->border_w = border_w;
        slot->border_a = border_a;
    }
    float er = hex_glass_radius(radius, h);
    bool cr_changed = create || slot->hidden || fabsf(slot->r - er) > 0.01f;
    bool size_changed = create || slot->hidden || fabsf(slot->w - w) > 0.01f || fabsf(slot->h - h) > 0.01f;
    hex_apply_glass_pill(slot->view, slot->rim, root.bounds.size.height, root.isFlipped, x, y, w, h, er, alpha, cr_changed);
    if (inset_pt > 0 && inset_a > 0 && MIN(w, h) > 2 * inset_pt) {
        bool new_inset = !slot->inset;
        if (new_inset) {
            slot->inset = hg_still([CALayer layer]);
            slot->inset.cornerCurve = kCACornerCurveContinuous;
            slot->inset.borderWidth = 0.65;
            [outer addSublayer:slot->inset];
        }
        if (create || new_inset || !hex_alpha_eq(slot->inset_a, inset_a, 0.001f)) {
            slot->inset.borderColor = [NSColor colorWithWhite:1 alpha:inset_a].CGColor;
            slot->inset_a = inset_a;
        }
        if (slot->inset.hidden) slot->inset.hidden = NO;
        if (new_inset || size_changed || cr_changed || fabsf(slot->inset_pt - inset_pt) > 0.01f) {
            slot->inset.frame = CGRectInset(outer.bounds, inset_pt, inset_pt);
            slot->inset.cornerRadius = MAX(0, er - inset_pt);
        }
    } else if (slot->inset && !slot->inset.hidden) {
        slot->inset.hidden = YES;
    }
    slot->inset_pt = inset_pt;
    slot->x = x;
    slot->y = y;
    slot->w = w;
    slot->h = h;
    slot->r = er;
    slot->a = alpha;
    slot->hidden = false;
    slot->initialized = true;
    if (out_changed) *out_changed = true;
    return true;
}

uint64_t hex_mac_hud_set_glass_slot(
    uint64_t slot, float x, float y, float w, float h, float r, float a,
    uint64_t style_val, float tint_alpha, float border_w, float border_a, float inset_pt, float inset_a, uint64_t border_rgb)
{
    if (slot >= HexGlassCount || style_val > 1) return 0;
    __block uint64_t rc = 0;
    hud_on_main(^{
        if (glass_slot_unchanged(&hud_glass[slot], x, y, w, h, r, a, style_val, tint_alpha, border_w, border_a, inset_pt, inset_a, border_rgb)) {
            rc = 1u;
            return;
        }
        @autoreleasepool {
            NSView *root = hud_window().contentView;
            if (!root) return;
            // Return 2 when mutated so caller flushes Metal with PRESENT_SYNC_TX in the same implicit CATransaction.
            [CATransaction setDisableActions:YES];
            bool changed = false;
            if (update_glass(root, (unsigned)slot, x, y, w, h, r, a, style_val, tint_alpha, border_w, border_a, inset_pt, inset_a, border_rgb, &changed))
                rc = changed ? 2u : 1u;
        }
    });
    return rc;
}

// Regular, clear, smoked (default), pure, crystal.
static atomic_uint_fast64_t g_hud_glass_preset = 2u;

uint64_t hex_mac_hud_set_glass_style(uint64_t preset) {
    atomic_store_explicit(&g_hud_glass_preset, preset > 4u ? 0u : preset, memory_order_release);
    return 1u;
}

uint64_t hex_mac_hud_set_glass_pills(
    float px, float py, float pw, float ph, float pr, float pa,
    float cx, float cy, float cw, float ch, float cr, float ca)
{
    static const float tints[] = { .22f, .12f, .46f, 0, 0 };
    uint64_t preset = atomic_load_explicit(&g_hud_glass_preset, memory_order_acquire);
    uint64_t style = preset == 1 || preset == 2 || preset == 4;
    float tint = tints[preset];
    __block uint64_t rc = 0;
    hud_on_main(^{
        if (g_extra_glass_hidden &&
            glass_slot_unchanged(&hud_glass[0], px, py, pw, ph, pr, pa, style, tint, 0, 0, 0, 0, 0) &&
            glass_slot_unchanged(&hud_glass[1], cx, cy, cw, ch, cr, ca, style, tint, 0, 0, 0, 0, 0)) {
            rc = 1u;
            return;
        }
        @autoreleasepool {
            NSView *root = hud_window().contentView;
            if (!root) return;
            [CATransaction setDisableActions:YES];
            bool changed = false;
            if (!g_extra_glass_hidden) {
                for (unsigned i = 2; i < HexGlassCount; ++i) {
                    NSView *extra = hud_glass[i].view;
                    if (extra && !extra.hidden) {
                        extra.hidden = YES;
                        changed = true;
                    }
                    hud_glass[i].hidden = true;
                }
                g_extra_glass_hidden = true;
            }
            // Metal's GLASS_OBSIDIAN directional Fresnel rim + inner pearl sheen owns the edge (zero double rim!).
            bool pill = update_glass(root, 0, px, py, pw, ph, pr, pa, style, tint, 0, 0, 0, 0, 0, &changed);
            bool words = update_glass(root, 1, cx, cy, cw, ch, cr, ca, style, tint, 0, 0, 0, 0, 0, &changed);
            if (pill && words) rc = changed ? 2u : 1u;
        }
    });
    return rc;
}

uint64_t hex_mac_hud_set_alpha(float alpha) {
    __block uint64_t ok = 0;
    float clamped = (alpha != alpha || alpha > 1.0f) ? 1.0f : (alpha < 0.0f ? 0.0f : alpha);
    hud_on_main(^{
        @autoreleasepool {
            NSWindow *w = hud_window();
            if (w) {
                CGFloat cur = w.alphaValue;
                CGFloat dst = (CGFloat)clamped;
                if ((dst <= 0.0) != (cur <= 0.0) || (dst >= 1.0) != (cur >= 1.0) || fabs(cur - dst) > 0.0005)
                    w.alphaValue = dst;
                ok = 1u;
            }
        }
    });
    return ok;
}

uint64_t hex_mac_hud_poll_hover(
    float hx, float hy, float hw, float hh, float end_width, uint64_t interactive, float *out_xy, uint64_t cap)
{
    // Only the presented controls receive panel events. The rest of the
    // transparent overlay reports coordinates without blocking other windows.
    if (!out_xy || cap < 2u) return 0;
    out_xy[0] = -1.0f;
    out_xy[1] = -1.0f;
    if (cap >= 3u) out_xy[2] = 0.0f;
    __block uint64_t inside_flag = 0u;
    hud_on_main(^{
        @autoreleasepool {
            NSWindow *w = hud_window();
            if (!w || !w.contentView) return;
            if (!interactive) {
                if (!w.ignoresMouseEvents) w.ignoresMouseEvents = YES;
                return;
            }
            NSView *root = w.contentView;
            NSPoint pt = [root convertPoint:w.mouseLocationOutsideOfEventStream fromView:nil];
            float mx = (float)pt.x;
            float my = (float)(root.isFlipped ? pt.y : root.bounds.size.height - pt.y);
            bool inside = end_width > 0 && mx >= hx && mx <= hx + hw && my >= hy && my <= hy + hh &&
                          (mx <= hx + end_width || mx >= hx + hw - end_width);
            // A held drag owns the stream even outside the original pill.
            BOOL accept = inside || interactive == 2;
            if (w.ignoresMouseEvents != !accept) w.ignoresMouseEvents = !accept;
            if (cap >= 3) out_xy[2] = (NSEvent.pressedMouseButtons & 1) ? 1.0f : 0.0f;
            out_xy[0] = mx;
            out_xy[1] = my;
            inside_flag = inside ? 1u : 0u;
        }
    });
    return inside_flag;
}
