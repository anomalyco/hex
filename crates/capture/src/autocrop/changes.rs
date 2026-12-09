//! What changed on screen between two keyframes.

use super::Rect;
use crate::model::RgbaFrame;

/// Coarse regions that differ between two frames (of any sizes, compared by position), as
/// normalized `[x0, y0, x1, y1]` boxes, largest first.
pub fn change_regions(prev: &RgbaFrame, cur: &RgbaFrame) -> Vec<Rect> {
    const COLS: usize = 64;
    const SAMPLES: usize = 8;
    if prev.width < COLS as u32 || cur.width < COLS as u32 || prev.height < 8 || cur.height < 8 {
        return Vec::new();
    }
    let (w, h) = (cur.width as usize, cur.height as usize);
    let cell = w / COLS;
    let rows = (h / cell).max(1);
    let luma = |f: &RgbaFrame, nx: f32, ny: f32| {
        let x = ((nx * f.width as f32) as usize).min(f.width as usize - 1);
        let y = ((ny * f.height as f32) as usize).min(f.height as usize - 1);
        let i = (y * f.width as usize + x) * 4;
        // A buffer shorter than its stated size reads as black past its end.
        f.rgba.get(i..i + 3).map_or(0, |p| {
            (u32::from(p[0]) * 3 + u32::from(p[1]) * 6 + u32::from(p[2])) / 10
        })
    };
    let mut changed = vec![false; COLS * rows];
    for row in 0..rows {
        for col in 0..COLS {
            let mut diff = 0_u64;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let nx = (col as f32 + (sx as f32 + 0.5) / SAMPLES as f32) / COLS as f32;
                    let ny = (row as f32 + (sy as f32 + 0.5) / SAMPLES as f32) / rows as f32;
                    diff += u64::from(luma(prev, nx, ny).abs_diff(luma(cur, nx, ny)));
                }
            }
            let n = (SAMPLES * SAMPLES) as u64;
            // Scrawl's keyframe badge sits in a top corner and differs on every frame.
            let badge =
                row * cell < h * 6 / 100 && !(COLS * 6 / 100..COLS * 94 / 100).contains(&col);
            changed[row * COLS + col] = !badge && diff / n >= 10;
        }
    }
    // Connected changed cells (8-neighbour) become one box; lone cells are noise.
    let mut seen = vec![false; changed.len()];
    let mut boxes = Vec::new();
    for start in 0..changed.len() {
        if !changed[start] || seen[start] {
            continue;
        }
        let mut stack = vec![start];
        seen[start] = true;
        let (mut c0, mut r0, mut c1, mut r1, mut count) = (COLS, rows, 0, 0, 0);
        while let Some(i) = stack.pop() {
            let (r, c) = (i / COLS, i % COLS);
            (c0, r0, c1, r1) = (c0.min(c), r0.min(r), c1.max(c), r1.max(r));
            count += 1;
            for dr in -1_i32..=1 {
                for dc in -1_i32..=1 {
                    let (nr, nc) = (r as i32 + dr, c as i32 + dc);
                    if nr < 0 || nc < 0 || nr >= rows as i32 || nc >= COLS as i32 {
                        continue;
                    }
                    let j = nr as usize * COLS + nc as usize;
                    if changed[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        if count >= 2 {
            boxes.push((
                (c1 - c0 + 1) * (r1 - r0 + 1),
                [
                    c0 as f32 / COLS as f32,
                    r0 as f32 / rows as f32,
                    (c1 + 1) as f32 / COLS as f32,
                    (r1 + 1) as f32 / rows as f32,
                ],
            ));
        }
    }
    boxes.sort_by_key(|b| std::cmp::Reverse(b.0));
    boxes.into_iter().take(8).map(|(_, b)| b).collect()
}
