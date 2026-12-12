//! Normalized rectangles and the geometry Auto-crop builds on.

/// `[x0, y0, x1, y1]`, normalized to the capture.
pub type Rect = [f32; 4];

pub const FULL: Rect = [0.0, 0.0, 1.0, 1.0];

pub fn area(r: Rect) -> f32 {
    (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0)
}

pub fn union(a: Rect, b: Rect) -> Rect {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

pub fn intersect(a: Rect, b: Rect) -> Rect {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

pub fn iou(a: Rect, b: Rect) -> f32 {
    let i = area(intersect(a, b));
    let u = area(a) + area(b) - i;
    if u <= 0.0 { 0.0 } else { i / u }
}

pub fn contains(outer: Rect, inner: Rect) -> bool {
    const E: f32 = 1e-4;
    inner[0] >= outer[0] - E
        && inner[1] >= outer[1] - E
        && inner[2] <= outer[2] + E
        && inner[3] <= outer[3] + E
}

pub(super) fn clip01(r: Rect) -> Rect {
    intersect(r, FULL)
}

pub(super) fn union_opt(a: Option<Rect>, b: Rect) -> Rect {
    a.map_or(b, |a| union(a, b))
}

/// Whether `inner`'s size fits inside `outer`'s, wherever it sits.
pub(super) fn fits(inner: Rect, outer: Rect) -> bool {
    inner[2] - inner[0] <= outer[2] - outer[0] && inner[3] - inner[1] <= outer[3] - outer[1]
}
