// Screenshot Editor v4: arrow geometry (straight, curved, elbow), independent
// start/end caps, hit-testing, and 24x24 vector icons (single-TU, se_ prefix).
#ifndef HEX_SHOT_EDITOR_ARROW_H
#define HEX_SHOT_EDITOR_ARROW_H

#import "shot_editor_types.h"

static inline CGFloat se_dist_seg(CGPoint p, CGPoint a, CGPoint b) {
    CGFloat vx = b.x - a.x, vy = b.y - a.y, l2 = vx * vx + vy * vy;
    if (l2 <= 1e-6) return hypot(p.x - a.x, p.y - a.y);
    CGFloat t = fmin(fmax(((p.x - a.x) * vx + (p.y - a.y) * vy) / l2, 0.0), 1.0);
    return hypot(p.x - (a.x + vx * t), p.y - (a.y + vy * t));
}

static inline CGFloat se_arrow_default_bend(CGPoint a, CGPoint b) {
    CGFloat len = hypot(b.x - a.x, b.y - a.y);
    if (!isfinite(len) || len < 2.0) return 0.0;
    return -0.22 * len;
}

static inline CGPoint se_arrow_quad_ctrl(CGPoint a, CGPoint b, CGFloat bend) {
    CGFloat dx = b.x - a.x, dy = b.y - a.y, len = hypot(dx, dy);
    CGPoint mid = CGPointMake(0.5 * (a.x + b.x), 0.5 * (a.y + b.y));
    if (len <= 1e-4) return mid;
    CGFloat nx = -dy / len, ny = dx / len;
    return CGPointMake(mid.x + nx * (2.0 * bend), mid.y + ny * (2.0 * bend));
}

static inline CGPoint se_arrow_quad_eval(CGPoint a, CGPoint c, CGPoint b, CGFloat t) {
    CGFloat u = 1.0 - t;
    return CGPointMake(u * u * a.x + 2.0 * u * t * c.x + t * t * b.x,
                       u * u * a.y + 2.0 * u * t * c.y + t * t * b.y);
}

static inline void se_arrow_elbow_pts(CGPoint a, CGPoint b, CGFloat bend, CGPoint out[4]) {
    CGFloat dx = b.x - a.x, dy = b.y - a.y;
    out[0] = a;
    out[3] = b;
    if (fabs(dx) >= fabs(dy)) {
        CGFloat mx = 0.5 * (a.x + b.x) + bend;
        out[1] = CGPointMake(mx, a.y);
        out[2] = CGPointMake(mx, b.y);
    } else {
        CGFloat my = 0.5 * (a.y + b.y) + bend;
        out[1] = CGPointMake(a.x, my);
        out[2] = CGPointMake(b.x, my);
    }
}

static inline CGPoint se_arrow_bend_point(CGPoint a, CGPoint b, SeArrowKind kind, CGFloat bend) {
    CGPoint mid = CGPointMake(0.5 * (a.x + b.x), 0.5 * (a.y + b.y));
    if (kind == SE_ARROW_CURVED) {
        CGFloat dx = b.x - a.x, dy = b.y - a.y, len = hypot(dx, dy);
        if (len <= 1e-4) return mid;
        return CGPointMake(mid.x - (dy / len) * bend, mid.y + (dx / len) * bend);
    }
    if (kind == SE_ARROW_ELBOW) {
        CGPoint pts[4];
        se_arrow_elbow_pts(a, b, bend, pts);
        return CGPointMake(0.5 * (pts[1].x + pts[2].x), 0.5 * (pts[1].y + pts[2].y));
    }
    return mid;
}

static inline CGFloat se_arrow_bend_from_point(CGPoint a, CGPoint b, SeArrowKind kind, CGPoint pt) {
    CGFloat dx = b.x - a.x, dy = b.y - a.y;
    CGPoint mid = CGPointMake(0.5 * (a.x + b.x), 0.5 * (a.y + b.y));
    if (kind == SE_ARROW_ELBOW) {
        return fabs(dx) >= fabs(dy) ? (pt.x - mid.x) : (pt.y - mid.y);
    }
    CGFloat len = hypot(dx, dy);
    if (len <= 1e-4) return 0.0;
    CGFloat nx = -dy / len, ny = dx / len;
    return (pt.x - mid.x) * nx + (pt.y - mid.y) * ny;
}

static inline CGPoint se_arrow_unit(CGPoint from, CGPoint to, CGPoint fallback) {
    CGFloat dx = to.x - from.x, dy = to.y - from.y, len = hypot(dx, dy);
    if (len > 1e-3) return CGPointMake(dx / len, dy / len);
    return fallback;
}

static inline CGFloat se_arrow_cap_trim(SeArrowCap cap, CGFloat head, CGFloat lw) {
    if (cap == SE_CAP_TRIANGLE) return fmin(head * 0.88, fmax(head * 0.72, lw * 0.55));
    if (cap == SE_CAP_DOT) return fmax(lw * 1.25, head * 0.26) * 0.4;
    return 0.0;
}

static inline void se_draw_arrow_cap(CGContextRef ctx, CGPoint tip, CGPoint dir,
                                     SeArrowCap cap, CGFloat head, CGFloat lw, SeRgba col) {
    if (cap == SE_CAP_NONE || head <= 0.5) return;
    if (cap == SE_CAP_CHEVRON) {
        CGContextBeginPath(ctx);
        for (int sgn = -1; sgn <= 1; sgn += 2) {
            CGFloat ca = cos(sgn * 0.55), sa = sin(sgn * 0.55);
            CGContextMoveToPoint(ctx, tip.x, tip.y);
            CGContextAddLineToPoint(ctx, tip.x + (-dir.x * ca + dir.y * sa) * head,
                                         tip.y + (-dir.x * sa - dir.y * ca) * head);
        }
        CGContextSetLineWidth(ctx, lw);
        se_set_stroke(ctx, col);
        CGContextStrokePath(ctx);
    } else if (cap == SE_CAP_TRIANGLE) {
        CGFloat bx = tip.x - dir.x * (head * 0.92), by = tip.y - dir.y * (head * 0.92);
        CGFloat px = -dir.y * (head * 0.52), py = dir.x * (head * 0.52);
        CGContextBeginPath(ctx);
        CGContextMoveToPoint(ctx, tip.x, tip.y);
        CGContextAddLineToPoint(ctx, bx + px, by + py);
        CGContextAddLineToPoint(ctx, bx - px, by - py);
        CGContextClosePath(ctx);
        se_set_fill(ctx, col);
        CGContextFillPath(ctx);
    } else if (cap == SE_CAP_DOT) {
        CGFloat r = fmax(lw * 1.25, head * 0.26);
        CGContextBeginPath(ctx);
        CGContextAddEllipseInRect(ctx, CGRectMake(tip.x - r, tip.y - r, r * 2.0, r * 2.0));
        se_set_fill(ctx, col);
        CGContextFillPath(ctx);
    }
}

static inline void se_draw_arrow_mark(CGContextRef ctx, CGPoint a, CGPoint b,
                                      SeStyle st, CGFloat bend, CGFloat scale) {
    if (!ctx) return;
    CGFloat sz = st.size > 0 ? (CGFloat)st.size : 4.0;
    CGFloat lw = sz * scale;
    SeRgba col = se_rgba(st.color, 1.0);
    CGFloat chord = hypot(b.x - a.x, b.y - a.y);
    BOOL both = (st.arrowStartCap != SE_CAP_NONE && st.arrowEndCap != SE_CAP_NONE);
    CGFloat maxFrac = both ? 0.45 : 0.6;
    CGFloat idealHead = (9.0 + sz * 2.5) * scale;

    CGContextSaveGState(ctx);
    CGContextSetLineCap(ctx, kCGLineCapRound);
    CGContextSetLineJoin(ctx, kCGLineJoinRound);
    CGContextSetLineWidth(ctx, lw);
    se_set_stroke(ctx, col);

    if (st.arrowKind == SE_ARROW_CURVED && fabs(bend) > 0.25 && chord > 0.5) {
        CGPoint c = se_arrow_quad_ctrl(a, b, bend);
        CGFloat d0 = hypot(c.x - a.x, c.y - a.y), d1 = hypot(b.x - c.x, b.y - c.y);
        CGFloat arcLen = 0.5 * (chord + d0 + d1);
        CGFloat head = fmin(arcLen * maxFrac, idealHead);
        CGFloat t0 = se_arrow_cap_trim(st.arrowStartCap, head, lw);
        CGFloat t1 = se_arrow_cap_trim(st.arrowEndCap, head, lw);
        CGFloat u0 = t0 > 0.0 ? fmin(t0 / fmax(2.0 * d0, 1e-3), 0.45) : 0.0;
        CGFloat u1 = t1 > 0.0 ? 1.0 - fmin(t1 / fmax(2.0 * d1, 1e-3), 0.45) : 1.0;
        if (u0 < u1 - 1e-3) {
            CGPoint p0 = se_arrow_quad_eval(a, c, b, u0);
            CGPoint p2 = se_arrow_quad_eval(a, c, b, u1);
            CGFloat w0 = (1.0 - u0) * (1.0 - u1);
            CGFloat w1 = (1.0 - u0) * u1 + u0 * (1.0 - u1);
            CGFloat w2 = u0 * u1;
            CGPoint p1 = CGPointMake(w0 * a.x + w1 * c.x + w2 * b.x,
                                     w0 * a.y + w1 * c.y + w2 * b.y);
            CGContextBeginPath(ctx);
            CGContextMoveToPoint(ctx, p0.x, p0.y);
            CGContextAddQuadCurveToPoint(ctx, p1.x, p1.y, p2.x, p2.y);
            CGContextStrokePath(ctx);
        }
        CGPoint sDir = se_arrow_unit(c, a, se_arrow_unit(b, a, CGPointMake(-1, 0)));
        CGPoint eDir = se_arrow_unit(c, b, se_arrow_unit(a, b, CGPointMake(1, 0)));
        se_draw_arrow_cap(ctx, a, sDir, st.arrowStartCap, head, lw, col);
        se_draw_arrow_cap(ctx, b, eDir, st.arrowEndCap, head, lw, col);
    } else if (st.arrowKind == SE_ARROW_ELBOW && chord > 0.5) {
        CGPoint pts[4];
        se_arrow_elbow_pts(a, b, bend, pts);
        CGFloat l0 = hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
        CGFloat l1 = hypot(pts[2].x - pts[1].x, pts[2].y - pts[1].y);
        CGFloat l2 = hypot(pts[3].x - pts[2].x, pts[3].y - pts[2].y);
        CGFloat total = l0 + l1 + l2;
        CGFloat head = fmin(total * maxFrac, idealHead);
        CGPoint fbS = se_arrow_unit(b, a, CGPointMake(-1, 0));
        CGPoint fbE = se_arrow_unit(a, b, CGPointMake(1, 0));
        CGPoint sDir = l0 > 0.5 ? se_arrow_unit(pts[1], pts[0], fbS)
                                : (l1 > 0.5 ? se_arrow_unit(pts[2], pts[1], fbS) : fbS);
        CGPoint eDir = l2 > 0.5 ? se_arrow_unit(pts[2], pts[3], fbE)
                                : (l1 > 0.5 ? se_arrow_unit(pts[1], pts[2], fbE) : fbE);
        CGFloat t0 = se_arrow_cap_trim(st.arrowStartCap, head, lw);
        CGFloat t1 = se_arrow_cap_trim(st.arrowEndCap, head, lw);
        CGPoint s0 = pts[0], s3 = pts[3];
        if (l0 > 0.5) {
            CGFloat k = fmin(t0, fmax(0.0, l0 - 0.1));
            s0 = CGPointMake(pts[0].x - sDir.x * k, pts[0].y - sDir.y * k);
        } else if (l1 > 0.5) {
            CGFloat k = fmin(t0, fmax(0.0, l1 * 0.45));
            s0 = CGPointMake(pts[1].x - sDir.x * k, pts[1].y - sDir.y * k);
            pts[1] = s0;
        }
        if (l2 > 0.5) {
            CGFloat k = fmin(t1, fmax(0.0, l2 - 0.1));
            s3 = CGPointMake(pts[3].x - eDir.x * k, pts[3].y - eDir.y * k);
        } else if (l1 > 0.5) {
            CGFloat k = fmin(t1, fmax(0.0, l1 * 0.45));
            s3 = CGPointMake(pts[2].x - eDir.x * k, pts[2].y - eDir.y * k);
            pts[2] = s3;
        }
        CGFloat tl0 = hypot(pts[1].x - s0.x, pts[1].y - s0.y);
        CGFloat tl1 = hypot(pts[2].x - pts[1].x, pts[2].y - pts[1].y);
        CGFloat tl2 = hypot(s3.x - pts[2].x, s3.y - pts[2].y);
        if (tl0 + tl1 + tl2 > 0.5) {
            CGFloat rMax = fmin(10.0 * scale, 0.5 * tl1);
            CGFloat r1 = fmin(rMax, 0.5 * tl0), r2 = fmin(rMax, 0.5 * tl2);
            CGContextBeginPath(ctx);
            CGContextMoveToPoint(ctx, s0.x, s0.y);
            if (r1 > 0.5) CGContextAddArcToPoint(ctx, pts[1].x, pts[1].y, pts[2].x, pts[2].y, r1);
            else CGContextAddLineToPoint(ctx, pts[1].x, pts[1].y);
            if (r2 > 0.5) CGContextAddArcToPoint(ctx, pts[2].x, pts[2].y, s3.x, s3.y, r2);
            else CGContextAddLineToPoint(ctx, pts[2].x, pts[2].y);
            CGContextAddLineToPoint(ctx, s3.x, s3.y);
            CGContextStrokePath(ctx);
        }
        se_draw_arrow_cap(ctx, a, sDir, st.arrowStartCap, head, lw, col);
        se_draw_arrow_cap(ctx, b, eDir, st.arrowEndCap, head, lw, col);
    } else if (chord > 0.5) {
        CGPoint u = CGPointMake((b.x - a.x) / chord, (b.y - a.y) / chord);
        CGFloat head = fmin(chord * maxFrac, idealHead);
        CGFloat t0 = se_arrow_cap_trim(st.arrowStartCap, head, lw);
        CGFloat t1 = se_arrow_cap_trim(st.arrowEndCap, head, lw);
        if (t0 + t1 < chord - 0.5) {
            CGContextBeginPath(ctx);
            CGContextMoveToPoint(ctx, a.x + u.x * t0, a.y + u.y * t0);
            CGContextAddLineToPoint(ctx, b.x - u.x * t1, b.y - u.y * t1);
            CGContextStrokePath(ctx);
        }
        se_draw_arrow_cap(ctx, a, CGPointMake(-u.x, -u.y), st.arrowStartCap, head, lw, col);
        se_draw_arrow_cap(ctx, b, u, st.arrowEndCap, head, lw, col);
    } else {
        CGContextBeginPath(ctx);
        CGContextMoveToPoint(ctx, a.x, a.y);
        CGContextAddLineToPoint(ctx, a.x + 0.01, a.y);
        CGContextStrokePath(ctx);
    }
    CGContextRestoreGState(ctx);
}

static inline BOOL se_hit_arrow_mark(CGPoint a, CGPoint b, SeStyle st, CGFloat bend,
                                     CGPoint pt, CGFloat tolPx) {
    if (st.arrowKind == SE_ARROW_CURVED && fabs(bend) > 0.25) {
        CGPoint c = se_arrow_quad_ctrl(a, b, bend);
        CGPoint prev = a;
        for (int i = 1; i <= 20; i++) {
            CGPoint cur = se_arrow_quad_eval(a, c, b, (CGFloat)i / 20.0);
            if (se_dist_seg(pt, prev, cur) <= tolPx) return YES;
            prev = cur;
        }
        return NO;
    }
    if (st.arrowKind == SE_ARROW_ELBOW) {
        CGPoint pts[4];
        se_arrow_elbow_pts(a, b, bend, pts);
        for (int i = 0; i < 3; i++) {
            if (se_dist_seg(pt, pts[i], pts[i + 1]) <= tolPx) return YES;
        }
        return NO;
    }
    return se_dist_seg(pt, a, b) <= tolPx;
}

static inline BOOL se_draw_arrow_icon(CGContextRef ctx, SeIconId ic, CGRect box, NSColor *color) {
    switch (ic) {
        case SE_IC_ARROW_STRAIGHT:
        case SE_IC_ARROW_CURVED:
        case SE_IC_ARROW_ELBOW:
        case SE_IC_CAP_NONE:
        case SE_IC_CAP_CHEVRON_S:
        case SE_IC_CAP_CHEVRON_E:
        case SE_IC_CAP_TRI_S:
        case SE_IC_CAP_TRI_E:
        case SE_IC_CAP_DOT_S:
        case SE_IC_CAP_DOT_E:
            break;
        default:
            return NO;
    }
    if (!ctx || !color || CGRectIsEmpty(box)) return YES;
    CGContextSaveGState(ctx);
    if (hg_y_down(ctx)) {
        CGContextTranslateCTM(ctx, box.origin.x, box.origin.y);
        CGContextScaleCTM(ctx, box.size.width / 24.0, box.size.height / 24.0);
    } else {
        CGContextTranslateCTM(ctx, box.origin.x, box.origin.y + box.size.height);
        CGContextScaleCTM(ctx, box.size.width / 24.0, -box.size.height / 24.0);
    }
    CGColorRef cgCol = color.CGColor;
    CGContextSetStrokeColorWithColor(ctx, cgCol);
    CGContextSetFillColorWithColor(ctx, cgCol);
    CGContextSetLineWidth(ctx, 2.0);
    CGContextSetLineCap(ctx, kCGLineCapRound);
    CGContextSetLineJoin(ctx, kCGLineJoinRound);
    CGContextBeginPath(ctx);
    switch (ic) {
        case SE_IC_ARROW_STRAIGHT: // M4 12h16M15 7l5 5-5 5
            CGContextMoveToPoint(ctx, 4.0, 12.0);
            CGContextAddLineToPoint(ctx, 20.0, 12.0);
            CGContextMoveToPoint(ctx, 15.0, 7.0);
            CGContextAddLineToPoint(ctx, 20.0, 12.0);
            CGContextAddLineToPoint(ctx, 15.0, 17.0);
            CGContextStrokePath(ctx);
            break;
        case SE_IC_ARROW_CURVED: // PR #4783: M4 17Q12 2 20 14M20 8v6h-6
            CGContextMoveToPoint(ctx, 4.0, 17.0);
            CGContextAddQuadCurveToPoint(ctx, 12.0, 2.0, 20.0, 14.0);
            CGContextMoveToPoint(ctx, 20.0, 8.0);
            CGContextAddLineToPoint(ctx, 20.0, 14.0);
            CGContextAddLineToPoint(ctx, 14.0, 14.0);
            CGContextStrokePath(ctx);
            break;
        case SE_IC_ARROW_ELBOW: // M5 18V9h14M14 4.5 19 9l-5 4.5
            CGContextMoveToPoint(ctx, 5.0, 18.0);
            CGContextAddLineToPoint(ctx, 5.0, 9.0);
            CGContextAddLineToPoint(ctx, 19.0, 9.0);
            CGContextMoveToPoint(ctx, 14.0, 4.5);
            CGContextAddLineToPoint(ctx, 19.0, 9.0);
            CGContextAddLineToPoint(ctx, 14.0, 13.5);
            CGContextStrokePath(ctx);
            break;
        case SE_IC_CAP_NONE: // M4 12h16
            CGContextMoveToPoint(ctx, 4.0, 12.0);
            CGContextAddLineToPoint(ctx, 20.0, 12.0);
            CGContextStrokePath(ctx);
            break;
        case SE_IC_CAP_CHEVRON_S: // M4 12h16M9.5 6.5 4 12l5.5 5.5
            CGContextMoveToPoint(ctx, 4.0, 12.0);
            CGContextAddLineToPoint(ctx, 20.0, 12.0);
            CGContextMoveToPoint(ctx, 9.5, 6.5);
            CGContextAddLineToPoint(ctx, 4.0, 12.0);
            CGContextAddLineToPoint(ctx, 9.5, 17.5);
            CGContextStrokePath(ctx);
            break;
        case SE_IC_CAP_CHEVRON_E: // M4 12h16M14.5 6.5 20 12l-5.5 5.5
            CGContextMoveToPoint(ctx, 4.0, 12.0);
            CGContextAddLineToPoint(ctx, 20.0, 12.0);
            CGContextMoveToPoint(ctx, 14.5, 6.5);
            CGContextAddLineToPoint(ctx, 20.0, 12.0);
            CGContextAddLineToPoint(ctx, 14.5, 17.5);
            CGContextStrokePath(ctx);
            break;
        case SE_IC_CAP_TRI_S: // M10 12h10 + M3 12l8-5.5v11Z
            CGContextMoveToPoint(ctx, 10.0, 12.0);
            CGContextAddLineToPoint(ctx, 20.0, 12.0);
            CGContextStrokePath(ctx);
            CGContextBeginPath(ctx);
            CGContextMoveToPoint(ctx, 3.0, 12.0);
            CGContextAddLineToPoint(ctx, 11.0, 6.5);
            CGContextAddLineToPoint(ctx, 11.0, 17.5);
            CGContextClosePath(ctx);
            CGContextFillPath(ctx);
            break;
        case SE_IC_CAP_TRI_E: // M4 12h10 + M21 12l-8-5.5v11Z
            CGContextMoveToPoint(ctx, 4.0, 12.0);
            CGContextAddLineToPoint(ctx, 14.0, 12.0);
            CGContextStrokePath(ctx);
            CGContextBeginPath(ctx);
            CGContextMoveToPoint(ctx, 21.0, 12.0);
            CGContextAddLineToPoint(ctx, 13.0, 6.5);
            CGContextAddLineToPoint(ctx, 13.0, 17.5);
            CGContextClosePath(ctx);
            CGContextFillPath(ctx);
            break;
        case SE_IC_CAP_DOT_S: // M8 12h12 + circle(7,12,3.5)
            CGContextMoveToPoint(ctx, 8.0, 12.0);
            CGContextAddLineToPoint(ctx, 20.0, 12.0);
            CGContextStrokePath(ctx);
            CGContextFillEllipseInRect(ctx, CGRectMake(3.5, 8.5, 7.0, 7.0));
            break;
        case SE_IC_CAP_DOT_E: // M4 12h12 + circle(17,12,3.5)
            CGContextMoveToPoint(ctx, 4.0, 12.0);
            CGContextAddLineToPoint(ctx, 16.0, 12.0);
            CGContextStrokePath(ctx);
            CGContextFillEllipseInRect(ctx, CGRectMake(13.5, 8.5, 7.0, 7.0));
            break;
        default:
            break;
    }
    CGContextRestoreGState(ctx);
    return YES;
}

#endif // HEX_SHOT_EDITOR_ARROW_H
