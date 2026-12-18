//! 2D geometry for DB post-processing: hull, minimum-area rectangle,
//! PaddleOCR point ordering, and box unclip.

pub(super) type Pt = (f32, f32);

pub(super) fn convex_hull(points: &[Pt]) -> Vec<Pt> {
    let mut pts = points.to_vec();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    pts.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    let n = pts.len();
    if n < 3 {
        return pts;
    }
    let cross = |o: Pt, a: Pt, b: Pt| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let mut hull: Vec<Pt> = Vec::with_capacity(2 * n);
    for &p in &pts {
        while hull.len() >= 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
            hull.pop();
        }
        hull.push(p);
    }
    let lower = hull.len() + 1;
    for &p in pts.iter().rev().skip(1) {
        while hull.len() >= lower && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
            hull.pop();
        }
        hull.push(p);
    }
    hull.pop();
    hull
}

pub(super) fn min_area_rect(points: &[Pt]) -> ([Pt; 4], f32) {
    let hull = convex_hull(points);
    if hull.len() < 3 {
        let (mut minx, mut miny, mut maxx, mut maxy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in points {
            minx = minx.min(x);
            miny = miny.min(y);
            maxx = maxx.max(x);
            maxy = maxy.max(y);
        }
        let r = [(minx, miny), (maxx, miny), (maxx, maxy), (minx, maxy)];
        return (r, (maxx - minx).min(maxy - miny));
    }
    let n = hull.len();
    let mut best_area = f32::MAX;
    let mut best: [Pt; 4] = [(0.0, 0.0); 4];
    for i in 0..n {
        let p0 = hull[i];
        let p1 = hull[(i + 1) % n];
        let dx = p1.0 - p0.0;
        let dy = p1.1 - p0.1;
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-6 {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        let (mut min_u, mut max_u) = (f32::MAX, f32::MIN);
        let (mut min_v, mut max_v) = (f32::MAX, f32::MIN);
        for &(x, y) in &hull {
            let u = x * ux + y * uy;
            let v = -x * uy + y * ux;
            min_u = min_u.min(u);
            max_u = max_u.max(u);
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
        let area = (max_u - min_u) * (max_v - min_v);
        if area < best_area {
            best_area = area;
            let to_xy = |u: f32, v: f32| (u * ux - v * uy, u * uy + v * ux);
            best = [
                to_xy(min_u, min_v),
                to_xy(max_u, min_v),
                to_xy(max_u, max_v),
                to_xy(min_u, max_v),
            ];
        }
    }
    let w = dist(best[0], best[1]);
    let h = dist(best[1], best[2]);
    (best, w.min(h))
}

pub(super) fn order_box(box4: [Pt; 4]) -> [Pt; 4] {
    let mut pts = box4;
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (tl, bl) = if pts[1].1 > pts[0].1 {
        (pts[0], pts[1])
    } else {
        (pts[1], pts[0])
    };
    let (tr, br) = if pts[3].1 > pts[2].1 {
        (pts[2], pts[3])
    } else {
        (pts[3], pts[2])
    };
    [tl, tr, br, bl]
}

/// Expand a quad by pushing each edge outward by `distance` along its own
/// normal, matching pyclipper's offset for rectangular boxes without scaling
/// errors on wide, short lines.
pub(super) fn unclip(box4: [Pt; 4], ratio: f32) -> [Pt; 4] {
    let area = poly_area(&box4).abs();
    let perim = poly_perimeter(&box4);
    if perim < 1e-6 {
        return box4;
    }
    let distance = area * ratio / perim;
    let cx = box4.iter().map(|p| p.0).sum::<f32>() / 4.0;
    let cy = box4.iter().map(|p| p.1).sum::<f32>() / 4.0;
    let mut normals = [(0.0f32, 0.0f32); 4];
    for i in 0..4 {
        let a = box4[i];
        let b = box4[(i + 1) % 4];
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let len = (ex * ex + ey * ey).sqrt();
        if len < 1e-6 {
            return box4;
        }
        let mut n = (-ey / len, ex / len);
        let mid = ((a.0 + b.0) * 0.5 - cx, (a.1 + b.1) * 0.5 - cy);
        if n.0 * mid.0 + n.1 * mid.1 < 0.0 {
            n = (-n.0, -n.1);
        }
        normals[i] = n;
    }
    let mut out = [(0.0f32, 0.0f32); 4];
    for i in 0..4 {
        let n_prev = normals[(i + 3) % 4];
        let n_next = normals[i];
        let denom = 1.0 + (n_prev.0 * n_next.0 + n_prev.1 * n_next.1);
        if denom.abs() < 1e-6 {
            out[i] = box4[i];
            continue;
        }
        let scale = distance / denom;
        out[i] = (
            box4[i].0 + (n_prev.0 + n_next.0) * scale,
            box4[i].1 + (n_prev.1 + n_next.1) * scale,
        );
    }
    out
}

pub(super) fn dist(a: Pt, b: Pt) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn poly_area(p: &[Pt; 4]) -> f32 {
    let mut s = 0.0;
    for i in 0..4 {
        let j = (i + 1) % 4;
        s += p[i].0 * p[j].1 - p[j].0 * p[i].1;
    }
    s / 2.0
}

fn poly_perimeter(p: &[Pt; 4]) -> f32 {
    (0..4).map(|i| dist(p[i], p[(i + 1) % 4])).sum()
}

pub(super) fn point_in_quad(px: f32, py: f32, q: &[Pt; 4]) -> bool {
    let mut inside = false;
    let mut j = 3;
    for i in 0..4 {
        let (xi, yi) = q[i];
        let (xj, yj) = q[j];
        if ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / (yj - yi + f32::EPSILON) + xi)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}
