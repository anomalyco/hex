//! DB post-processing: probability map to text boxes.

use super::geometry::{Pt, min_area_rect, order_box, point_in_quad, unclip};
use super::recognize::Preprocessed;

#[derive(Clone, Copy)]
pub(super) struct DetParams {
    pub thresh: f32,
    pub box_thresh: f32,
    pub unclip_ratio: f32,
    pub min_size: f32,
    pub max_candidates: usize,
}

impl Default for DetParams {
    fn default() -> Self {
        Self {
            thresh: 0.2,
            box_thresh: 0.45,
            unclip_ratio: 1.4,
            min_size: 3.0,
            max_candidates: 3000,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct DetectedBox {
    pub points: [Pt; 4],
    #[allow(dead_code)]
    pub score: f32,
}

pub(super) fn db_postprocess(
    prob: &[f32],
    net_w: usize,
    net_h: usize,
    pre: &Preprocessed,
    p: &DetParams,
) -> Vec<DetectedBox> {
    if net_w == 0 || net_h == 0 || prob.len() != net_w * net_h {
        return Vec::new();
    }
    let mut seen = vec![false; prob.len()];
    let mut queue: Vec<usize> = Vec::new();
    let mut boxes = Vec::new();
    for start in 0..prob.len() {
        if boxes.len() >= p.max_candidates {
            break;
        }
        if seen[start] || prob[start] <= p.thresh {
            continue;
        }
        seen[start] = true;
        queue.clear();
        queue.push(start);
        let mut head = 0usize;
        let mut count = 0usize;
        let mut row_min = vec![i32::MAX; net_h];
        let mut row_max = vec![-1i32; net_h];
        while head < queue.len() {
            let idx = queue[head];
            head += 1;
            count += 1;
            let y = idx / net_w;
            let x = idx % net_w;
            if (x as i32) < row_min[y] {
                row_min[y] = x as i32;
            }
            if (x as i32) > row_max[y] {
                row_max[y] = x as i32;
            }
            let y0 = y.saturating_sub(1);
            let y1 = (y + 1).min(net_h - 1);
            let x0 = x.saturating_sub(1);
            let x1 = (x + 1).min(net_w - 1);
            for ny in y0..=y1 {
                for nx in x0..=x1 {
                    let nidx = ny * net_w + nx;
                    if !seen[nidx] && prob[nidx] > p.thresh {
                        seen[nidx] = true;
                        queue.push(nidx);
                    }
                }
            }
        }
        if count < 4 {
            continue;
        }
        // Row extrema have the same convex hull as every pixel in the blob.
        let mut points: Vec<Pt> = Vec::with_capacity(net_h * 2);
        for (y, &max) in row_max.iter().enumerate() {
            if max >= 0 {
                let min = row_min[y] as f32;
                let max = max as f32;
                points.push((min, y as f32));
                if max != min {
                    points.push((max, y as f32));
                }
            }
        }
        let (raw_box, sside) = min_area_rect(&points);
        if sside < p.min_size {
            continue;
        }
        let raw_box = order_box(raw_box);
        let score = box_score(prob, net_w, net_h, &raw_box);
        if score < p.box_thresh {
            continue;
        }
        let expanded = unclip(raw_box, p.unclip_ratio);
        let (final_box, sside2) = min_area_rect(&expanded);
        if sside2 < p.min_size + 2.0 {
            continue;
        }
        let final_box = order_box(final_box);
        let ow = pre.orig_w as f32;
        let oh = pre.orig_h as f32;
        let mut mapped = [(0.0f32, 0.0f32); 4];
        for i in 0..4 {
            let x = (final_box[i].0 / pre.ratio_w).clamp(0.0, ow);
            let y = (final_box[i].1 / pre.ratio_h).clamp(0.0, oh);
            mapped[i] = (x.round(), y.round());
        }
        boxes.push(DetectedBox {
            points: mapped,
            score,
        });
    }
    boxes
}

fn box_score(prob: &[f32], w: usize, h: usize, q: &[Pt; 4]) -> f32 {
    let xs = [q[0].0, q[1].0, q[2].0, q[3].0];
    let ys = [q[0].1, q[1].1, q[2].1, q[3].1];
    let xmin = xs.iter().copied().fold(f32::MAX, f32::min).floor().max(0.0) as usize;
    let xmax = xs
        .iter()
        .copied()
        .fold(f32::MIN, f32::max)
        .ceil()
        .min((w - 1) as f32)
        .max(0.0) as usize;
    let ymin = ys.iter().copied().fold(f32::MAX, f32::min).floor().max(0.0) as usize;
    let ymax = ys
        .iter()
        .copied()
        .fold(f32::MIN, f32::max)
        .ceil()
        .min((h - 1) as f32)
        .max(0.0) as usize;
    if xmax < xmin || ymax < ymin {
        return 0.0;
    }
    let mut sum = 0.0f32;
    let mut count = 0u32;
    for y in ymin..=ymax {
        for x in xmin..=xmax {
            if point_in_quad(x as f32 + 0.5, y as f32 + 0.5, q) {
                sum += prob[y * w + x];
                count += 1;
            }
        }
    }
    if count == 0 { 0.0 } else { sum / count as f32 }
}
